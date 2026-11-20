"""A whole folder batch (Rust, ``imaging::batch::Batch``) against Pillow doing the same steps file by file.

Pillow writes a folder of small pictures (PNG, a grey PNG, lossless WebP and JPEG, some with an EXIF orientation,
one in a subfolder); examples/batch_folder_reference.rs runs it through AutoOrient, Resize LongEdge 40 (Lanczos 3)
and Invert on stored values, on all threads with three items in flight and a small memory budget, writing PNG
files with the folder layout kept. Here Pillow does the same with ``ImageOps.exif_transpose``, ``resize``
(LANCZOS) and ``ImageOps.invert``, and the files must match.

Tolerances: the names and sizes exact; Lanczos resizing two codes with a mean under 0.3 (Pillow 12.3: one code,
means 0.11 to 0.20; Pillow uses 8-bit fixed-point coefficients, brightkiln float32 weights, as in
test_batch_reference.py); the JPEG inputs add the two decoders' differences (libjpeg's and brightkiln's IDCT and
colour conversion round differently): three codes and a mean under 0.4 (12.3: two codes, means 0.20 and 0.22).
"""
import os
import shutil
import subprocess

import pytest

np = pytest.importorskip("numpy", reason="the folder reference needs numpy (pip install numpy pillow)")
Image = pytest.importorskip("PIL.Image", reason="the folder reference needs Pillow (pip install pillow)")
from PIL import ImageOps  # noqa: E402  (after the skip above)

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")

# input name (relative): (mode, width, height, EXIF orientation or None)
INPUTS = {
    "a.png": ("RGB", 64, 48, None),
    "b.png": ("RGB", 50, 70, 6),
    "grey.png": ("L", 61, 33, None),
    "sub/c.webp": ("RGB", 72, 40, 3),
    "sub/d.jpg": ("RGB", 64, 48, 8),
    "sub/e.jpg": ("RGB", 33, 57, None),
}

# output name: (largest difference allowed, largest mean difference allowed)
TOLERANCES = {
    "a.png": (2, 0.3),
    "b.png": (2, 0.3),
    "grey.png": (2, 0.3),
    "sub/c.png": (2, 0.3),
    "sub/d.png": (3, 0.4),
    "sub/e.png": (3, 0.4),
}


def picture(mode, w, h, seed):
    y, x = np.mgrid[0:h, 0:w]
    rng = np.random.default_rng(seed)
    noise = rng.integers(0, 24, size=(h, w))
    sq = ((x > w // 4) & (x < w // 2) & (y > h // 4) & (y < 3 * h // 4)) * 120
    r = (20 + 200 * x // w + noise) % 256
    g = (30 + sq + noise // 2) % 256
    b = (40 + 180 * y // h) % 256
    if mode == "L":
        return Image.fromarray(((r + g + b) // 3).astype(np.uint8), "L")
    return Image.fromarray(np.dstack([r, g, b]).astype(np.uint8), "RGB")


def save(img, path, orientation):
    kw = {}
    if orientation is not None:
        exif = Image.Exif()
        exif[0x0112] = orientation
        kw["exif"] = exif.tobytes()
    if path.endswith(".webp"):
        img.save(path, lossless=True, **kw)
    elif path.endswith(".jpg"):
        img.save(path, quality=95, subsampling=0, **kw)
    else:
        img.save(path, **kw)


def long_edge(w, h, n):
    # brightkiln rounds half away from zero; no case here lands on a half.
    if w >= h:
        return n, max(1, int(h * n / w + 0.5))
    return max(1, int(w * n / h + 0.5)), n


def reference(path):
    im = ImageOps.exif_transpose(Image.open(path))
    im = im.resize(long_edge(im.width, im.height, 40), Image.Resampling.LANCZOS)
    return ImageOps.invert(im)


@pytest.fixture(scope="module")
def folders(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust batch")
    base = tmp_path_factory.mktemp("batch_folder")
    src, out = base / "in", base / "out"
    for k, (name, (mode, w, h, orient)) in enumerate(INPUTS.items()):
        p = src / name
        p.parent.mkdir(parents=True, exist_ok=True)
        save(picture(mode, w, h, k), str(p), orient)
    run = subprocess.run(
        [cargo, "run", "--quiet", "--no-default-features", "--example", "batch_folder_reference", "--", str(src),
         str(out)],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    assert run.stdout.strip() == f"{len(INPUTS)} items: {len(INPUTS)} done", run.stdout
    return src, out


def test_files_written(folders):
    _, out = folders
    found = sorted(
        os.path.relpath(os.path.join(d, f), out).replace(os.sep, "/") for d, _, fs in os.walk(out) for f in fs
    )
    assert found == sorted(TOLERANCES)


@pytest.mark.parametrize("name", sorted(INPUTS))
def test_folder_batch_matches_pillow(folders, name):
    src, out = folders
    want = reference(str(src / name))
    got_name = os.path.splitext(name)[0] + ".png"
    got = Image.open(out / got_name)
    assert got.size == want.size and got.mode == want.mode, (got.size, got.mode, want.size, want.mode)
    d = np.abs(np.asarray(got, dtype=np.int32) - np.asarray(want, dtype=np.int32))
    most, mean = TOLERANCES[got_name]
    assert d.max() <= most, f"{name}: largest difference {d.max()} (mean {d.mean():.3f})"
    assert d.mean() <= mean, f"{name}: mean difference {d.mean():.3f}"
