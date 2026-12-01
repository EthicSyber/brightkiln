"""brightkiln's colour transforms (Rust, ``imaging::color``) against Little CMS, through Pillow's ImageCms.

examples/color_reference.rs writes brightkiln's built-in and built profiles as ICC files and transforms one 8-bit
image (every code of each channel, then seeded noise) between every pair of them. Here Little CMS reads the same
profile files and transforms the same pixels by the relative colorimetric intent.

Tolerance: one code. brightkiln computes in float64 and rounds once (its own exact rule); Little CMS optimises
8-bit matrix-shaper transforms with fixed-point tables, so it can land one code away.
"""
import io
import json
import os
import shutil
import subprocess

import pytest

ImageCms = pytest.importorskip("PIL.ImageCms", reason="the colour reference needs Pillow built with Little CMS")
from PIL import Image  # noqa: E402

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")


@pytest.fixture(scope="module")
def data(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    out = tmp_path_factory.mktemp("color_reference")
    subprocess.run([cargo, "run", "--quiet", "--example", "color_reference", "--", str(out)], cwd=ROOT, check=True)
    with open(out / "color.json") as f:
        return out, json.load(f)


def profile(out, name):
    with open(out / f"{name}.icc", "rb") as f:
        return ImageCms.ImageCmsProfile(io.BytesIO(f.read()))


def test_every_pair_within_one_code(data):
    out, meta = data
    w, h = meta["size"]
    worst = {}
    for case in meta["cases"]:
        src, dst = profile(out, case["src"]), profile(out, case["dst"])
        t = ImageCms.buildTransform(src, dst, case["in_mode"], case["out_mode"],
                                    renderingIntent=ImageCms.Intent.RELATIVE_COLORIMETRIC)
        with open(out / f"{case['name']}.in", "rb") as f:
            img = Image.frombytes(case["in_mode"], (w, h), f.read())
        want = ImageCms.applyTransform(img, t).tobytes()
        with open(out / f"{case['name']}.out", "rb") as f:
            got = f.read()
        assert len(got) == len(want), case["name"]
        diff = max(abs(a - b) for a, b in zip(got, want))
        worst[case["name"]] = diff
    bad = {k: v for k, v in worst.items() if v > 1}
    assert not bad, f"more than one code from Little CMS: {bad}"


def test_srgb_matches_little_cms_own_srgb(data):
    """brightkiln's built-in sRGB transforms as Little CMS's own built-in sRGB does."""
    out, meta = data
    w, h = meta["size"]
    ours, theirs = profile(out, "srgb"), ImageCms.createProfile("sRGB")
    p3 = profile(out, "p3")
    with open(out / "srgb_p3.in", "rb") as f:
        img = Image.frombytes("RGB", (w, h), f.read())
    a = ImageCms.applyTransform(img, ImageCms.buildTransform(ours, p3, "RGB", "RGB")).tobytes()
    b = ImageCms.applyTransform(img, ImageCms.buildTransform(theirs, p3, "RGB", "RGB")).tobytes()
    assert max(abs(x - y) for x, y in zip(a, b)) <= 1
