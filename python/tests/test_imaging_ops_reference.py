"""The reference cases of the adjustment, resampling and compositing checks, through Python (5c): each case that
examples/adjust_reference.rs, examples/resample_reference.rs and examples/composite_reference.rs run in Rust (and
test_adjust_reference.py, test_resample_reference.py and test_composite_reference.py check against numpy and
scipy) is run again with brightkiln.imaging's step methods and `composite` on the same input, and must give the
Rust output exactly (every value, at 32-bit float precision). The reference files are not changed; this extends
their checks to the Python path.
"""
import json
import os
import shutil
import struct
import subprocess

import pytest

from brightkiln.imaging import PixelFormat, Raster

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")


def run_example(name, out):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    subprocess.run([cargo, "run", "--quiet", "--example", name, "--", str(out)], cwd=ROOT, check=True)


@pytest.fixture(scope="module")
def adjust(tmp_path_factory):
    out = tmp_path_factory.mktemp("ops_adjust_reference")
    run_example("adjust_reference", out)
    with open(out / "adjust.json") as f:
        data = json.load(f)
    shutil.rmtree(out, ignore_errors=True)
    return data


@pytest.fixture(scope="module")
def resample(tmp_path_factory):
    out = tmp_path_factory.mktemp("ops_resample_reference")
    run_example("resample_reference", out)
    with open(out / "resample.json") as f:
        resize = json.load(f)
    with open(out / "affine.json") as f:
        affine = json.load(f)
    shutil.rmtree(out, ignore_errors=True)
    return resize, affine


def f32(v):
    return struct.unpack("=f", struct.pack("=f", v))[0]


def raster(w, h, px, depth, space, alpha=True):
    """The input raster from its normalized RGBA values (8-bit values are exact codes / 255)."""
    mode = "rgba" if alpha else "rgb"
    if depth == "u8":
        vals = [round(v * 255) for i, v in enumerate(px) if alpha or i % 4 != 3]
        return Raster.from_bytes(w, h, PixelFormat(mode, "u8", space), bytes(vals))
    vals = [v for i, v in enumerate(px) if alpha or i % 4 != 3]
    return Raster.from_bytes(w, h, PixelFormat(mode, "f32", space), struct.pack(f"={len(vals)}f", *vals))


def values(r):
    w, h = r.size
    return [f32(c) for y in range(h) for x in range(w) for c in r[x, y]]


def same(got, want):
    return got == [f32(v) for v in want]


def level(v):
    return {"in_black": v[0], "in_white": v[1], "gamma": v[2], "out_black": v[3], "out_white": v[4]}


def adjust_step(op, params):
    """The step (name, keys) for an adjust_reference case."""
    base = {"hsl_dark": "hsl", "levels_noclip": "levels", "color_balance_free": "color_balance",
            "white_balance_warm": "white_balance", "threshold_channels": "threshold",
            "equalize_luma": "equalize"}.get(op, op)
    p = dict(params)
    if base == "levels":
        p = {k: (level(v) if isinstance(v, list) else v) for k, v in p.items()}
    if base == "color_balance":
        p["preserve_luminosity"] = p.pop("preserve")
    if base == "equalize" and p.get("by") == "channel":
        p["by"] = "per_channel"
    return base, p


def test_adjustments_through_python_match_rust(adjust):
    images = adjust["images"]
    ran = 0
    for c in adjust["cases"]:
        im = images[c["image"]]
        depth = "u8" if im["bits"] == 8 else "f32"
        r = raster(im["w"], im["h"], im["px"], depth, "srgb", im["alpha"])
        name, keys = adjust_step(c["op"], c["params"])
        out = getattr(r, name)(light=c["light"], **keys)
        assert out.format.mode in ("rgba", "rgb") and (out.format.mode == "rgba") == c["out_alpha"], c["op"]
        assert same(values(out), c["out"]), f"{c['op']} {c['light']} {c['image']}"
        ran += 1
    assert ran == len(adjust["cases"]) and ran >= 150


def edge(e):
    return {"constant": e} if isinstance(e, list) else e


def test_resizes_through_python_match_rust(resample):
    resize, _ = resample
    for c in resize:
        space = "srgb" if c["srgb"] else "linear"
        r = raster(c["w"], c["h"], c["input"], c["depth"], space)
        keys = {"exact": [c["out_w"], c["out_h"]], "sampler": c["sampler"], "src": c["src"], "edge": edge(c["edge"])}
        if c["stored"]:
            keys["light"] = "stored"
        out = r.resize(**keys)
        assert out.size == (c["out_w"], c["out_h"]), c["name"]
        assert same(values(out), c["output"]), c["name"]
    assert len(resize) >= 100


def test_affine_transforms_through_python_match_rust(resample):
    _, affine = resample
    for c in affine:
        space = "srgb" if c["srgb"] else "linear"
        r = raster(c["w"], c["h"], c["input"], c["depth"], space)
        keys = {"matrix": c["m"], "sampler": c["sampler"], "frame": {"rect": c["frame"]}, "edge": edge(c["edge"])}
        if c["stored"]:
            keys["light"] = "stored"
        out = r.transform(**keys)
        assert out.size == (c["frame"][2], c["frame"][3]), c["name"]
        assert same(values(out), c["output"]), c["name"]
    assert len(affine) >= 200


@pytest.fixture(scope="module")
def compositing(tmp_path_factory):
    out = tmp_path_factory.mktemp("ops_composite_reference")
    run_example("composite_reference", out)
    with open(out / "composite.json") as f:
        data = json.load(f)
    shutil.rmtree(out, ignore_errors=True)
    return data


def snake(name):
    return "".join("_" + ch.lower() if ch.isupper() else ch for ch in name).lstrip("_")


def any_raster(im):
    """An input image of composite.json: grey or colour, with or without alpha, 8-bit or float sRGB."""
    w, h, px = im["w"], im["h"], im["px"]
    if not im["grey"]:
        return raster(w, h, px, "u8" if im["bits"] == 8 else "f32", "srgb", im["alpha"])
    keep = [v for i, v in enumerate(px) if i % 4 == 0 or (im["alpha"] and i % 4 == 3)]
    mode = "grey_alpha" if im["alpha"] else "grey"
    if im["bits"] == 8:
        return Raster.from_bytes(w, h, PixelFormat(mode, "u8"), bytes(round(v * 255) for v in keep))
    return Raster.from_bytes(w, h, PixelFormat(mode, "f32", "srgb"), struct.pack(f"={len(keep)}f", *keep))


def test_compositing_through_python_matches_rust(compositing):
    from brightkiln import imaging
    images = {k: any_raster(v) for k, v in compositing["images"].items()}
    for c in compositing["cases"]:
        keys = {"x": c["x"], "y": c["y"], "op": snake(c["op"]), "blend": snake(c["blend"]),
                "opacity": c["opacity"], "luma_weights": c["weights"], "light": c["light"]}
        mask = None
        if c["mask"]:
            mask = {"image": images[c["mask"]], "offset": [c["mx"], c["my"]], "channel": snake(c["channel"])}
        out = imaging.composite(images[c["dst"]], images[c["src"]], mask=mask, **keys)
        assert same(values(out), c["out"]), c
    assert len(compositing["cases"]) >= 500
