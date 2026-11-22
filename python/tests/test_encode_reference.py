"""brightkiln's JPEG encoder (Rust, ``imaging::jpeg::encode``) against Pillow (libjpeg-turbo), and its lossy WebP
encoder (``imaging::webp::encode`` with ``lossy``) against Pillow (libwebp).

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

Lossy WebP (the same pictures, and two with alpha: a cut-out with noise under its clear pixels and a soft
gradient; qualities 30 to 95 at efforts 0 to 6):

- Pillow decodes every file to exactly our decoder's pixels (RGB, or RGBA for the alpha pictures).
- Against Pillow's own encoder at the same quality and method: our file is 0.8 to 1.25 times its size and our PSNR
  against the source within 1 dB of Pillow's (for the alpha pictures: of the colour times alpha, and the alpha).
  At method 0 our file may be smaller still (down to 0.6 times): libwebp then fits its token probabilities to the
  first quarter of the macroblocks only and stores alpha less compactly (Pillow 12.3 with libwebp 1.6.0: 0.67 times
  for the screenshot, 0.79 for the cut-out). Elsewhere sizes were 0.90 to 1.01 times, PSNR within 0.32 dB.
- Animated lossy WebP (lossy frames, and each frame's smaller kind): Pillow composes every frame exactly as we
  do with libwebp's arithmetic (RGB compared where alpha is not 0).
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
    # alpha pictures (WebP only)
    if sd is not None:
        a = sd.astronaut()[:256, :256]
        yy, xx = np.mgrid[0:256, 0:256]
        r = np.sqrt((yy - 128.0) ** 2 + (xx - 128.0) ** 2)
        al = np.clip((100 - r) * 8, 0, 255).astype(np.uint8)
        rgba = np.dstack([a, al])
        under = al == 0
        rgba[under, :3] = rng.integers(0, 256, (int(under.sum()), 3), dtype=np.uint8)
        Image.fromarray(rgba, "RGBA").save(os.path.join(folder, "alpha_cutout.png"))
    g = np.zeros((90, 130, 4), np.uint8)
    g[..., 0] = np.arange(130)[None, :] * 2
    g[..., 1] = np.arange(90)[:, None] * 2
    g[..., 2] = 90
    g[..., 3] = (np.arange(130)[None, :] * 255 // 129)
    Image.fromarray(g, "RGBA").save(os.path.join(folder, "alpha_gradient.png"))
    return names + ["screenshot", "noise"]


@pytest.fixture(scope="module")
def outputs(tmp_path_factory):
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
    return str(src), str(out)


def load_cases(outputs, name):
    src, out = outputs
    with open(os.path.join(out, name)) as f:
        return [(c, src, out) for c in json.load(f)]


@pytest.fixture(scope="module")
def cases(outputs):
    return load_cases(outputs, "cases.json")


@pytest.fixture(scope="module")
def webp_cases(outputs):
    return load_cases(outputs, "webp_cases.json")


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


def visible(a):
    """RGBA as the colour times alpha (what shows) and the alpha; RGB as it is."""
    a = a.astype(np.float64)
    if a.shape[-1] == 4:
        return np.concatenate([a[..., :3] * a[..., 3:] / 255.0, a[..., 3:]], axis=-1)
    return a


def test_pillow_decodes_our_webp_files_exactly(webp_cases):
    # 8 settings per source: at least the screenshot, the noise and the alpha gradient (24 cases); 80 with
    # scikit-image's pictures
    assert len(webp_cases) >= 24
    for c, _, out in webp_cases:
        im = Image.open(os.path.join(out, c["webp"]))
        im.load()
        assert im.size == (c["width"], c["height"]), c
        assert im.mode == ("RGBA" if c["channels"] == 4 else "RGB"), (c, im.mode)
        ours = np.fromfile(os.path.join(out, c["raw"]), dtype=np.uint8).reshape(c["height"], c["width"], -1)
        theirs = np.asarray(im)
        assert np.array_equal(ours, theirs), (c["webp"], np.abs(ours.astype(int) - theirs.astype(int)).max())


def test_webp_size_and_quality_match_pillows_encoder(webp_cases):
    for c, src, out in webp_cases:
        mode = "RGBA" if c["channels"] == 4 else "RGB"
        source = Image.open(os.path.join(src, c["source"])).convert(mode)
        ref = io.BytesIO()
        source.save(ref, "WEBP", quality=c["quality"], method=c["method"])
        theirs = ref.getvalue()
        with open(os.path.join(out, c["webp"]), "rb") as f:
            ours = f.read()
        s = visible(np.asarray(source))
        p_ours = psnr(s, visible(np.asarray(Image.open(io.BytesIO(ours)).convert(mode))))
        p_theirs = psnr(s, visible(np.asarray(Image.open(io.BytesIO(theirs)).convert(mode))))
        ratio = len(ours) / len(theirs)
        lo = 0.6 if c["method"] == 0 else 0.8
        assert lo <= ratio <= 1.25, (c["webp"], ratio, len(ours), len(theirs))
        assert abs(p_ours - p_theirs) <= 1.0, (c["webp"], p_ours, p_theirs)


@pytest.fixture(scope="module")
def anim_cases(outputs):
    return load_cases(outputs, "anim_cases.json")


def test_pillow_composes_our_lossy_animations_exactly(anim_cases):
    if not anim_cases:
        pytest.skip("the animation cases need scikit-image's pictures")
    for c, _, out in anim_cases:
        im = Image.open(os.path.join(out, c["webp"]))
        assert im.n_frames == c["frames"], c
        ours = np.fromfile(os.path.join(out, c["raw"]), dtype=np.uint8).reshape(c["frames"], c["height"], c["width"], 4)
        for i in range(c["frames"]):
            im.seek(i)
            theirs = np.asarray(im.convert("RGBA")).copy()
            mine = ours[i].copy()
            mine[mine[..., 3] == 0] = 0
            theirs[theirs[..., 3] == 0] = 0
            assert np.array_equal(mine, theirs), (c["webp"], i, np.abs(mine.astype(int) - theirs.astype(int)).max())
