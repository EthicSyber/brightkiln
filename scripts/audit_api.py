#!/usr/bin/env python3
"""Report where the C API, the Rust sources and the Python bindings stray from brightkiln's API conventions.

    python3 scripts/audit_api.py           # from the repo: prints the report (0.36's inventory came from it)
    python3 scripts/audit_api.py --check   # exits 1, naming each call, if a C call breaks the conventions

`--check` (0.36; run by tests/api_conventions.rs) holds the C API to the conventions 0.36 set: every call returns
a status (`int32_t`) unless it is a `*_live_handles` count or listed in VALUE_CALLS (calls that cannot fail on a
valid handle, as the 0.36 audit found them: add a new one there only if it truly cannot fail); every `_new` has a
`_free` (but NO_FREE); every `_free` returns a status; handle out-parameters are named `out_*`; and Python names every
C call (but C_ONLY, each with its reason); and the header holds no names but the library's own.

It reads include/brightkiln.h, src/ffi_*.rs and python/brightkiln. Its groups are leads, checked by hand: a
crate-private function the C API calls may only be a helper, and names are matched as words.
"""
import collections
import os
import re
import sys

args = [a for a in sys.argv[1:] if a != "--check"]
check = "--check" in sys.argv[1:]
root = args[0] if args else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
hdr = open(os.path.join(root, "include/brightkiln.h"), encoding="utf-8").read()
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
            py += open(os.path.join(d, f), encoding="utf-8").read()
prefixes = set(re.findall(r'["\'](bk_\w+_)["\']', py))
quoted = set(re.findall(r'["\'](\w+)["\']', py))
# C calls Python does without on purpose: it builds the struct itself, generates its key table from the same source,
# or takes every output's bytes when it makes a report.
C_ONLY = {
    # keys.py is generated from the same table by scripts/gen_keys.py
    "bk_key_count", "bk_key_info",
    # gamepad.py holds the names (test_gamepad.py compares them with these)
    "bk_gamepad_button_name", "bk_gamepad_axis_name",
    # Python's model of a curve takes all places at once, so num.optimize.fit goes by bk_least_squares; its arrays are freed one by one
    "bk_fit", "bk_fit_free",
    # num.autodiff is written in Python, for whole arrays and slopes of slopes: a call for each number would take far longer
    "bk_tape_new", "bk_tape_free", "bk_tape_live_handles", "bk_tape_clear", "bk_tape_variable", "bk_tape_binary", "bk_tape_unary", "bk_tape_known", "bk_tape_slopes",
    # Python takes every output's bytes when it makes a Report
    "bk_img_report_item_output_bytes",
    # Python reads a type's layout once (names, kinds, options) and finds fields by name in it
    "bk_ecs_field_index", "bk_ecs_event_field_index",
    # Python makes pages from data.Element objects, and reads trusted HTML in its place itself
    "bk_html_add_text", "bk_html_add_trusted",
    # Python's Generator.integers takes any range, not only one from 0
    "bk_random_below",
}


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
        for m in re.finditer(r"pub\((?:crate|super|in [\w:]+)\)\s+(?:const\s+)?(?:unsafe\s+)?fn\s+(\w+)", open(p, encoding="utf-8").read()):
            pubcrate.setdefault(m.group(1), []).append(os.path.relpath(p, root))
ffi_src = {}
for f in os.listdir(os.path.join(root, "src")):
    if f.startswith("ffi") and f.endswith(".rs"):
        ffi_src[f] = open(os.path.join(root, "src", f), encoding="utf-8").read()
for name, where in sorted(pubcrate.items()):
    users = [f for f, s in ffi_src.items() if re.search(r"[.:]" + name + r"\s*[(:<]", s)]
    if users and len(name) > 3:
        out["crate-private fns the C API calls (Rust may lack them)"].append(f"{name} [{', '.join(sorted(set(where)))}] <- {', '.join(sorted(users))}")

# Calls that may return a value rather than a status: they cannot fail on a valid handle (0.36's audit).
VALUE_CALLS = {
    "bk_adler32", "bk_audio_detect_format", "bk_audio_midi_frequency", "bk_crc32", "bk_display_cursor",
    "bk_display_window_id", "bk_fft_fast_length", "bk_font_builtin_data", "bk_gpu_canvas_height", "bk_gpu_canvas_width",
    "bk_gpu_image_height", "bk_gpu_image_width", "bk_gpu_window_cursor", "bk_gpu_window_id", "bk_img_step_count",
    "bk_img_view_live_threads", "bk_img_warning_count", "bk_key_count", "bk_last_error_message",
    "bk_surface_height", "bk_surface_pixels", "bk_surface_width", "bk_timers_count", "bk_timers_next_due",
    "bk_timers_now", "bk_timers_poll", "bk_version", "bk_window_options",
} | {n for n in funcs if n.startswith("bk_num_")}  # (functions of numbers: NaN is their answer where there is none)
# `_new` calls whose objects another call frees (documented with the call).
NO_FREE = {"bk_gpu_window_image"}  # freed with bk_gpu_image_free

# Names in the header without the library's prefix, from before this was checked (0.36).
OLD_NAMES = {"BusId", "Mods", "Projective", "MAX_GUIDES", "GUIDE_REACH", "RULER_MAJOR_GAP", "RULER_MINOR_GAP"}

if check:
    problems = []
    # a system's functions and types, declared in a module cbindgen reads (0.36): `/// cbindgen:ignore` on the module
    names = set(re.findall(r"^extern\s[^;(]*?(\w+)\(", hdr_nc, re.M)) | set(re.findall(r"^\} (\w+);", hdr_nc, re.M))
    names |= set(re.findall(r"^typedef [^{};()]*?(\w+);", hdr_nc, re.M))
    names |= set(re.findall(r"^typedef [^{};()]*\(\*(\w+)\)", hdr_nc, re.M)) | set(re.findall(r"^#define (\w+)", hdr_nc, re.M))
    for n in sorted(names - OLD_NAMES):
        if not re.match(r"(bk_|Bk|BK_)", n):
            problems.append(f"{n} is in the header but not named bk_*, Bk* or BK_*: rename it, or keep cbindgen off its module")
    for n, (ret, ps) in sorted(funcs.items()):
        if ret != "int32_t" and not n.endswith("_live_handles") and n not in VALUE_CALLS:
            problems.append(f"{n} returns {ret}, not a status (int32_t); results go through out_* pointers")
        for p in ps:
            pn = p.split()[-1].lstrip("*")
            pt = p[: p.rfind(pn)].strip()
            if pt.endswith("**") and "Bk" in pt and not pn.startswith("out"):
                problems.append(f"{n}: the handle out-parameter {pn} is not named out_*")
    for t in out["_new without _free"]:
        if t not in NO_FREE:
            problems.append(f"{t}_new has no {t}_free")
    for n in out["C functions Python never calls"]:
        problems.append(f"{n} is not named by the Python bindings (call it, or list it in C_ONLY with the reason)")
    stale = [n for n in VALUE_CALLS | C_ONLY if n not in funcs] + [t for t in NO_FREE if t + "_new" not in funcs]
    for n in sorted(stale):
        problems.append(f"{n} is listed in audit_api.py but not in the header: take it off the list")
    for x in problems:
        print(x)
    print(f"{len(funcs)} C functions checked: {len(problems)} problem(s)")
    sys.exit(1 if problems else 0)

print(f"{len(funcs)} C functions in the header\n")
for k, v in out.items():
    print(f"## {k} ({len(v)})")
    for x in v:
        print("  " + x)
    print()
