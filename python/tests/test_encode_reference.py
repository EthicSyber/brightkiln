"""brightkiln's JPEG encoder (Rust, ``imaging::jpeg::encode``) against Pillow (libjpeg-turbo).

The source pictures are photos from scikit-image (astronaut, coffee, chelsea, rocket) and two drawn ones (a
screenshot-like image with text and flat colours, and noise). examples/encode_reference.rs encodes each with fixed
settings (qualities 50, 75 and 90, 4:4:4, 4:2:2 and 4:2:0, progressive, grey, CMYK and YCCK) and writes the files
and its own decoding of them. Here:

- Pillow reads every file: the same size and mode, and its pixels within a little of ours (the decoders differ
  only in their inverse DCT and chroma upsampling): at most 4 levels and a mean under 0.3 for colour, at most 2 (3 for
  ink) and a mean under 0.05 for grey and ink (Pillow 12.3: 3 levels, mean 0.11 at 4:2:0).
- Against Pillow's own encoder with the same quality, subsampling and progressive setting, with optimized Huffman
  tables: our file is 0.9 to 1.1 times its size and our PSNR against the source within 0.3 dB of Pillow's
  (Pillow 12.3: sizes 0.993 to 1.031 times, PSNR within 0.06 dB).
"""
import io
import json
import os
import shutil
import subprocess

import pytest

np = pytest.importorskip("numpy", reason="the encoder reference needs numpy (pip install numpy pillow)")
Image = pytest.importorskip("PIL.Image", reason="the encoder reference needs Pillow (pip install pillow)")
from PIL import ImageDraw  # noqa: E402  (after the skip above)

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")


def sources(folder):
    names = []
    try:
        import skimage.data as sd
    except ImportError:
        sd = None
    if sd is not None:
        for n in ["astronaut", "coffee", "chelsea", "rocket"]:
            Image.fromarray(getattr(sd, n)()).convert("RGB").save(os.path.join(folder, n + ".png"))
            names.append(n)
    shot = Image.new("RGB", (320, 200), (240, 240, 235))
    d = ImageDraw.Draw(shot)
    for i in range(8):
        d.rectangle([10 + 38 * i, 20, 40 + 38 * i, 60], fill=(30 * i, 200 - 20 * i, 90))
        d.text((12 + 38 * i, 70), "ab%d" % i, fill=(0, 0, 0))
    d.line([0, 199, 319, 100], fill=(200, 0, 0), width=3)
    shot.save(os.path.join(folder, "screenshot.png"))
    rng = np.random.default_rng(7)
    Image.fromarray(rng.integers(0, 256, (67, 93, 3), dtype=np.uint8)).save(os.path.join(folder, "noise.png"))
    return names + ["screenshot", "noise"]


@pytest.fixture(scope="module")
def cases(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    src = tmp_path_factory.mktemp("encode_reference_src")
    out = tmp_path_factory.mktemp("encode_reference_out")
    sources(str(src))
    subprocess.run(
        [cargo, "run", "--quiet", "--release", "--no-default-features", "--example", "encode_reference", "--",
         str(src), str(out)],
        cwd=ROOT,
        check=True,
    )
    with open(os.path.join(out, "cases.json")) as f:
        cs = json.load(f)
    return [(c, str(src), str(out)) for c in cs]


def psnr(a, b):
    m = ((a.astype(np.float64) - b.astype(np.float64)) ** 2).mean()
    return 99.0 if m == 0 else 10 * np.log10(255.0 * 255.0 / m)


def test_pillow_reads_our_files(cases):
    assert len(cases) >= 20
    for c, _, out in cases:
        im = Image.open(os.path.join(out, c["jpeg"]))
        im.load()
        assert im.size == (c["width"], c["height"]), c
        assert bool(im.info.get("progressive", 0)) == c["progressive"], c
        ours = np.fromfile(os.path.join(out, c["raw"]), dtype=np.uint8).reshape(c["height"], c["width"], -1)
        if c["color"] in ("cmyk", "ycck"):
            assert im.mode == "CMYK", c
            theirs = np.asarray(im)
            limit, mean = 3, 0.05
        elif c["color"] == "grey":
            assert im.mode == "L", c
            theirs = np.asarray(im)[..., None]
            limit, mean = 2, 0.05
        else:
            assert im.mode == "RGB", c
            theirs = np.asarray(im)
            limit, mean = 4, 0.3
        d = np.abs(ours.astype(int) - theirs.astype(int))
        assert d.max() <= limit and d.mean() < mean, (c["jpeg"], d.max(), d.mean())


def test_size_and_quality_match_pillows_encoder(cases):
    for c, src, out in cases:
        if c["color"] != "ycbcr":
            continue
        source = Image.open(os.path.join(src, c["source"])).convert("RGB")
        ref = io.BytesIO()
        source.save(ref, "JPEG", quality=c["quality"], subsampling=c["subsampling"], progressive=c["progressive"],
                    optimize=True)
        theirs = ref.getvalue()
        with open(os.path.join(out, c["jpeg"]), "rb") as f:
            ours = f.read()
        s = np.asarray(source)
        p_ours = psnr(s, np.asarray(Image.open(io.BytesIO(ours)).convert("RGB")))
        p_theirs = psnr(s, np.asarray(Image.open(io.BytesIO(theirs)).convert("RGB")))
        ratio = len(ours) / len(theirs)
        assert 0.9 <= ratio <= 1.1, (c["jpeg"], ratio)
        assert abs(p_ours - p_theirs) <= 0.3, (c["jpeg"], p_ours, p_theirs)
