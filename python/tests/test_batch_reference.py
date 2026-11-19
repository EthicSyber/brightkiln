"""brightkiln's pipelines (Rust, ``imaging::batch``) against Pillow doing the same steps.

examples/batch_reference.rs runs fixed pipelines over a small 8-bit RGB image (and an RGBA logo for the
watermark), with every step that has a light setting on stored values (as Pillow works), and writes the input,
the logo and the result to JSON. Here Pillow runs the same steps: ``transpose`` for turns and mirrors, ``crop``,
``ImageOps.expand``, ``resize`` (LANCZOS and BOX), ``ImageFilter.BoxBlur``, ``ImageOps.autocontrast``,
``ImageOps.invert``, ``convert("L")`` (Rec. 601 weights, which the pipeline is given), and ``alpha_composite`` for
the watermark.

Tolerances, each operation's own, with a little room over what Pillow 12.3 gives: moves, crops, padding and
inversion exact; box resampling, grey and compositing one code (exact with Pillow 12.3), box blur one code with a
mean under 0.05 (12.3: one pixel value in about 250 off by one); auto levels one code with a mean under 0.6 (Pillow
truncates its mapping, brightkiln rounds: about half the values are one lower in Pillow); Lanczos resizing two
codes and a mean under 0.15 (12.3: one code, mean 0.06; Pillow uses 8-bit fixed-point coefficients, brightkiln
float32 weights); the chained case two codes and a mean under 0.3 (12.3: one code, mean 0.18).
"""
import base64
import json
import os
import shutil
import subprocess

import pytest

np = pytest.importorskip("numpy", reason="the pipeline reference needs numpy (pip install numpy pillow)")
Image = pytest.importorskip("PIL.Image", reason="the pipeline reference needs Pillow (pip install pillow)")
from PIL import ImageFilter, ImageOps  # noqa: E402  (after the skip above)

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")


@pytest.fixture(scope="module")
def cases(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    out = tmp_path_factory.mktemp("batch_reference")
    subprocess.run(
        [cargo, "run", "--quiet", "--no-default-features", "--example", "batch_reference", "--", str(out)],
        cwd=ROOT,
        check=True,
    )
    with open(out / "batch.json") as f:
        return {c["name"]: c for c in json.load(f)}


def pil(d):
    return Image.frombytes(d["mode"], (d["w"], d["h"]), base64.b64decode(d["data"]))


def watermark(base, logo, margin=(4, 3)):
    x = base.width - logo.width - margin[0]
    y = base.height - logo.height - margin[1]
    out = base.convert("RGBA")
    out.alpha_composite(logo, (x, y))
    return out.convert("RGB")


def reference(name, img, logo):
    T = Image.Transpose
    if name == "orient_crop_pad":
        # brightkiln's Rotate90 is a quarter turn clockwise; Pillow's ROTATE_90 is anticlockwise
        im = img.transpose(T.ROTATE_270).transpose(T.FLIP_LEFT_RIGHT).crop((5, 6, 35, 26))
        return ImageOps.expand(im, border=(2, 3, 4, 5), fill=(255, 0, 0))
    if name == "rotate180_flip":
        return img.transpose(T.ROTATE_180).transpose(T.FLIP_TOP_BOTTOM)
    if name == "resize_lanczos":
        return img.resize((37, 23), Image.Resampling.LANCZOS)
    if name == "resize_box":
        return img.resize((16, 12), Image.Resampling.BOX)
    if name == "box_blur":
        return img.filter(ImageFilter.BoxBlur(2))
    if name == "auto_levels":
        return ImageOps.autocontrast(img, cutoff=0)
    if name == "invert":
        return ImageOps.invert(img)
    if name == "greyscale":
        return img.convert("L")
    if name == "watermark":
        return watermark(img, logo)
    if name == "web_chain":
        im = img.transpose(T.ROTATE_270)  # the EXIF orientation 6 (Rotate90)
        im = im.resize((24, 32), Image.Resampling.LANCZOS)  # long edge 32
        return watermark(im, logo).convert("L")
    raise KeyError(name)


# name: (largest difference allowed, largest mean difference allowed)
TOLERANCES = {
    "orient_crop_pad": (0, 0.0),
    "rotate180_flip": (0, 0.0),
    "invert": (0, 0.0),
    "resize_box": (1, 0.05),
    "greyscale": (1, 0.05),
    "watermark": (1, 0.05),
    "box_blur": (1, 0.05),
    "auto_levels": (1, 0.6),
    "resize_lanczos": (2, 0.15),
    "web_chain": (2, 0.3),
}


@pytest.mark.parametrize("name", sorted(TOLERANCES))
def test_pipeline_matches_pillow(cases, name):
    c = cases[name]
    want = reference(name, pil(c["input"]), pil(c["logo"]))
    got = pil(c["output"])
    assert got.size == want.size and got.mode == want.mode, (got.size, got.mode, want.size, want.mode)
    d = np.abs(np.asarray(got, dtype=np.int32) - np.asarray(want, dtype=np.int32))
    most, mean = TOLERANCES[name]
    assert d.max() <= most, f"{name}: largest difference {d.max()} (mean {d.mean():.3f})"
    assert d.mean() <= mean, f"{name}: mean difference {d.mean():.3f}"


def test_every_case_is_checked(cases):
    assert set(cases) == set(TOLERANCES)
