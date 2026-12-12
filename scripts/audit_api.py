#!/usr/bin/env python3
"""Report where the C API, the Rust sources and the Python bindings stray from brightkiln's API conventions.

    python3 scripts/audit_api.py        # from the repo: prints the report (dev/plan.md's inventory came from it)

It reads include/brightkiln.h, src/ffi_*.rs and python/brightkiln. Its groups are leads, checked by hand: a
crate-private function the C API calls may only be a helper, and names are matched as words.
"""
import collections
import os
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
hdr = open(os.path.join(root, "include/brightkiln.h")).read()
hdr_nc = re.sub(r"/\*.*?\*/", "", hdr, flags=re.S)
hdr_nc = re.sub(r"//[^\n]*", "", hdr_nc)
funcs = {}
for m in re.finditer(r"([A-Za-z_][\w \*]*?)\b(bk_\w+)\s*\(([^;{]*?)\)\s*;", hdr_nc, re.S):
    ret = " ".join(m.group(1).split())
    name = m.group(2)
    params = [" ".join(p.split()) for p in m.group(3).split(",") if p.strip() and p.strip() != "void"]
    funcs[name] = (ret, params)

def area(n):
    return n.split("_")[1]

out = collections.defaultdict(list)
for n, (ret, ps) in sorted(funcs.items()):
    if ret != "int32_t":
        out["returns other than a status (int32_t)"].append(f"{n} -> {ret}")
    for p in ps:
        pn = p.split()[-1].lstrip("*")
        pt = p[: p.rfind(pn)].strip()
        if re.search(r"path|file|dir|folder", pn) and "char" in pt and "out" not in pn:
            out["paths taken as char* (the system's bytes)"].append(f"{n}({pn})")
        if pt.endswith("**") and "Bk" in pt and not pn.startswith("out"):
            out["handle out-parameters not named out_*"].append(f"{n}({pn})")
    if n.endswith("_free") and ret != "void":
        out["_free returning a status"].append(n)
    if n.endswith("_free") and ret == "void":
        out["_free returning void"].append(n)

# _new / _free pairs
types = set()
for n in funcs:
    m = re.match(r"(bk_\w+?)_(new|free|clone|init)$", n)
    if m:
        types.add(m.group(1))
for t in sorted(types):
    if t + "_new" in funcs and t + "_free" not in funcs:
        out["_new without _free"].append(t)

# options: struct inits versus option text
for n in funcs:
    if n.endswith("_options_init") or n.endswith("_init") and "options" in n:
        out["options as C structs (_init)"].append(n)
    if re.search(r"_from_text$|_options_text|_set_options$", n):
        out["options as text"].append(n)

# controls: long calls taking BkControl versus a raw cancel flag
for n, (ret, ps) in funcs.items():
    j = " ".join(ps)
    if "BkControl" in j:
        out["take a BkControl"].append(n)
    elif re.search(r"cancel|progress", j):
        out["cancel/progress without BkControl"].append(f"{n}: {j}")

# Python: which C functions the bindings never name
py = ""
for d, _, fs in os.walk(os.path.join(root, "python/brightkiln")):
    for f in fs:
        if f.endswith(".py"):
            py += open(os.path.join(d, f)).read()
prefixes = set(re.findall(r'["\'](bk_\w+_)["\']', py))
quoted = set(re.findall(r'["\'](\w+)["\']', py))
# C calls Python does without on purpose: it builds the struct itself, generates its key table from the same source,
# or takes every output's bytes when it makes a report.
C_ONLY = {"bk_blit_options_init", "bk_key_count", "bk_key_info", "bk_img_report_item_output_bytes"}


def named(n):
    if n in C_ONLY:
        return True
    if n in py:
        return True
    return any(n.startswith(p) and n[len(p):] in quoted for p in prefixes)
for n in sorted(funcs):
    if not named(n):
        out["C functions Python never calls"].append(n)

# Rust: crate-private items the C API reaches
pubcrate = {}
for d, _, fs in os.walk(os.path.join(root, "src")):
    for f in fs:
        if not f.endswith(".rs") or f.startswith("ffi") or "tests" in f:
            continue
        p = os.path.join(d, f)
        for m in re.finditer(r"pub\((?:crate|super|in [\w:]+)\)\s+(?:const\s+)?(?:unsafe\s+)?fn\s+(\w+)", open(p).read()):
            pubcrate.setdefault(m.group(1), []).append(os.path.relpath(p, root))
ffi_src = {}
for f in os.listdir(os.path.join(root, "src")):
    if f.startswith("ffi") and f.endswith(".rs"):
        ffi_src[f] = open(os.path.join(root, "src", f)).read()
for name, where in sorted(pubcrate.items()):
    users = [f for f, s in ffi_src.items() if re.search(r"[.:]" + name + r"\s*[(:<]", s)]
    if users and len(name) > 3:
        out["crate-private fns the C API calls (Rust may lack them)"].append(f"{name} [{', '.join(sorted(set(where)))}] <- {', '.join(sorted(users))}")

print(f"{len(funcs)} C functions in the header\n")
for k, v in out.items():
    print(f"## {k} ({len(v)})")
    for x in v:
        print("  " + x)
    print()
