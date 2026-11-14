"""brightkiln's resampling (Rust, ``imaging::resample``) against an independent numpy/scipy reference.

examples/resample_reference.rs resizes fixed small images (every kernel; up, down, by 3.7 and mixed; sub-pixel source
windows reaching past every kind of edge; floats in linear light and 8-bit sRGB in linear or stored light; with and
without alpha) and writes inputs and results to JSON. Here the same resizes are computed in float64 from the kernels'
formulas (``np.sinc`` for Lanczos), with premultiplied alpha and the edge read as numpy padding gives it, and nearest
and bilinear upscaling are also checked against ``scipy.ndimage.map_coordinates``.

Tolerances: float images 1e-6 on premultiplied colour and on alpha (the library sums in float32); 8-bit images one
code (the reference is rounded from float64, the library from float32).
"""
import json
import os
import shutil
import subprocess

import pytest

# The reference needs numpy and scipy; without them the comparison is skipped with that reason.
np = pytest.importorskip("numpy", reason="the resampling reference needs numpy (pip install numpy scipy)")
scipy_ndimage = pytest.importorskip("scipy.ndimage", reason="the resampling reference needs scipy (pip install scipy)")

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")
F32_TOL = 1e-6


@pytest.fixture(scope="module")
def cases(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    out = tmp_path_factory.mktemp("resample_reference")
    subprocess.run([cargo, "run", "--quiet", "--example", "resample_reference", "--", str(out)], cwd=ROOT, check=True)
    with open(out / "resample.json") as f:
        return {c["name"]: c for c in json.load(f)}


def kernel(name, x):
    a = np.abs(x)
    if name == "bilinear":
        return np.maximum(0.0, 1.0 - a)
    if name in ("catmull_rom", "mitchell"):
        b, c = (0.0, 0.5) if name == "catmull_rom" else (1 / 3, 1 / 3)
        near = ((12 - 9 * b - 6 * c) * a**3 + (-18 + 12 * b + 6 * c) * a**2 + (6 - 2 * b)) / 6
        far = ((-b - 6 * c) * a**3 + (6 * b + 30 * c) * a**2 + (-12 * b - 48 * c) * a + (8 * b + 24 * c)) / 6
        return np.where(a < 1, near, np.where(a < 2, far, 0.0))
    if name == "lanczos3":
        return np.where(a < 3, np.sinc(x) * np.sinc(x / 3), 0.0)
    raise ValueError(name)


RADIUS = {"bilinear": 1, "catmull_rom": 2, "mitchell": 2, "lanczos3": 3}


def axis_weights(sampler, n, x0, span):
    """For each output pixel, (first source index, weights) along one axis, from the definitions."""
    out = []
    for i in range(n):
        if sampler == "box":
            a, b = x0 + i * span / n, x0 + (i + 1) * span / n
            ks = np.arange(np.floor(a), np.ceil(b))
            w = np.clip(np.minimum(b, ks + 1) - np.maximum(a, ks), 0, None)
        else:
            c = x0 + (i + 0.5) * span / n - 0.5
            f = min(n / span, 1.0)
            r = RADIUS[sampler] / f
            ks = np.arange(np.ceil(c - r), np.floor(c + r) + 1)
            w = kernel(sampler, (ks - c) * f)
        out.append((ks.astype(np.int64), w / w.sum()))
    return out


def edge_index(k, n, edge):
    """Where index k of an axis of n pixels reads (None: the edge colour)."""
    if 0 <= k < n:
        return k
    if edge == "clamp":
        return min(max(k, 0), n - 1)
    if edge == "wrap":
        return k % n
    if edge == "reflect":  # ... 1 0 | 0 1 ...
        p = k % (2 * n)
        return p if p < n else 2 * n - 1 - p
    if edge == "mirror":  # ... 2 1 | 0 1 2 ...
        if n == 1:
            return 0
        p = k % (2 * n - 2)
        return p if p < n else 2 * n - 2 - p
    return None


def premultiplied(px):
    out = px.copy()
    out[..., :3] *= px[..., 3:4]
    return out


def srgb_to_linear(v):
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


def linear_to_srgb(v):
    v = np.clip(v, 0, None)
    return np.where(v <= 0.0031308, v * 12.92, 1.055 * v ** (1 / 2.4) - 0.055)


def reference(c):
    """The resize in float64: straight RGBA, in the image's own space."""
    w, h, ow, oh = c["w"], c["h"], c["out_w"], c["out_h"]
    px = np.array(c["input"], dtype=np.float64).reshape(h, w, 4)
    stored = px.copy()
    linear = c["srgb"] and not c["stored"]
    if linear:
        px[..., :3] = srgb_to_linear(px[..., :3])
    edge = c["edge"]
    colour = None
    if edge == "transparent":
        colour = np.zeros(4)
    elif isinstance(edge, list):
        colour = np.array(edge, dtype=np.float64)
        if linear:
            colour[:3] = srgb_to_linear(colour[:3])
    x0, y0, sw, sh = c["src"]
    pm = premultiplied(px)
    pc = None if colour is None else premultiplied(colour[None, :])[0]

    def read(ky, kx):
        iy, ix = edge_index(ky, h, edge), edge_index(kx, w, edge)
        if iy is None or ix is None:
            return pc
        return pm[iy, ix]

    c_stored = None if colour is None else (np.zeros(4) if edge == "transparent" else np.array(edge, dtype=np.float64))
    if c["sampler"] == "nearest":
        out = np.zeros((oh, ow, 4))
        for j in range(oh):
            ky = int(np.floor(y0 + (j + 0.5) * sh / oh))
            for i in range(ow):
                kx = int(np.floor(x0 + (i + 0.5) * sw / ow))
                iy, ix = edge_index(ky, h, edge), edge_index(kx, w, edge)
                out[j, i] = c_stored if iy is None or ix is None else stored[iy, ix]
        return out, False
    wx = axis_weights(c["sampler"], ow, x0, sw)
    wy = axis_weights(c["sampler"], oh, y0, sh)
    # the source as the kernels read it, over every index they reach, then the separable sums as matrices
    lo_y, hi_y = min(int(k[0]) for k, _ in wy), max(int(k[-1]) for k, _ in wy)
    lo_x, hi_x = min(int(k[0]) for k, _ in wx), max(int(k[-1]) for k, _ in wx)
    ext = np.array([[read(ky, kx) for kx in range(lo_x, hi_x + 1)] for ky in range(lo_y, hi_y + 1)])
    my = np.zeros((oh, hi_y - lo_y + 1))
    for j, (ks, v) in enumerate(wy):
        my[j, ks - lo_y] = v
    mx = np.zeros((ow, hi_x - lo_x + 1))
    for i, (ks, v) in enumerate(wx):
        mx[i, ks - lo_x] = v
    out = np.einsum("jy,yxc,ix->jic", my, ext, mx)
    alpha = out[..., 3:4]
    with np.errstate(divide="ignore", invalid="ignore"):
        out[..., :3] = np.where(alpha > 1e-7, out[..., :3] / alpha, 0.0)
    return out, linear


def compare(c, ref, linear):
    got = np.array(c["output"], dtype=np.float64).reshape(c["out_h"], c["out_w"], 4)
    if c["depth"] == "u8":
        want = ref.copy()
        if linear:
            want[..., :3] = linear_to_srgb(want[..., :3])
        want = np.round(np.clip(want, 0, 1) * 255)
        diff = np.abs(np.round(got * 255) - want)
        assert diff.max() <= 1, f"{c['name']}: off by up to {diff.max()} codes"
    else:
        diff = np.abs(premultiplied(got) - premultiplied(ref))
        assert diff.max() <= F32_TOL, f"{c['name']}: off by {diff.max():.3g}"


def test_every_case_matches_the_reference(cases):
    assert len(cases) >= 6 * 18
    for c in cases.values():
        ref, linear = reference(c)
        compare(c, ref, linear)


def test_the_cases_cover_what_they_claim(cases):
    # windows reach past every edge, kernels widen on the way down, alpha varies, results ring past 0..1
    win = cases["lanczos3_window_constant"]
    assert win["src"][0] < 0 and win["src"][1] < 0
    assert win["src"][0] + win["src"][2] > win["w"] and win["src"][1] + win["src"][3] > win["h"]
    alphas = {v for v in cases["bilinear_up_alpha"]["input"][3::4]}
    assert len(alphas) == 5
    out = np.array(cases["lanczos3_up"]["output"])
    assert out.min() < 0 or out.max() > 1, "Lanczos should overshoot at the hard-edged square"
    assert len(axis_weights("lanczos3", 6, 0, 23)[0][1]) > 2 * 3 * 2


def scipy_resize(c, order):
    """Upscaling by scipy.ndimage.map_coordinates (no widening is needed when growing), clamped edges."""
    w, h, ow, oh = c["w"], c["h"], c["out_w"], c["out_h"]
    px = np.array(c["input"], dtype=np.float64).reshape(h, w, 4)
    x0, y0, sw, sh = c["src"]
    ys = y0 + (np.arange(oh) + 0.5) * sh / oh - 0.5
    xs = x0 + (np.arange(ow) + 0.5) * sw / ow - 0.5
    gy, gx = np.meshgrid(ys, xs, indexing="ij")
    pm = premultiplied(px) if order else px
    out = np.stack([scipy_ndimage.map_coordinates(pm[..., k], [gy, gx], order=order, mode="nearest") for k in range(4)], -1)
    if order:
        a = out[..., 3:4]
        out[..., :3] = np.where(a > 1e-7, out[..., :3] / np.where(a > 1e-7, a, 1), 0)
    return out


@pytest.mark.parametrize("name", ["bilinear_up", "bilinear_up_alpha", "bilinear_mixed", "nearest_up", "nearest_up_alpha"])
def test_upscaling_matches_scipy(cases, name):
    c = cases[name]
    order = 0 if name.startswith("nearest") else 1
    if name == "bilinear_mixed":
        # only the growing axis matches scipy's unwidened kernel: compare a case that grows on both axes instead
        c = cases["bilinear_up"]
    compare(c, scipy_resize(c, order), False)


def test_nearest_is_an_exact_pick(cases):
    for name, c in cases.items():
        if name.startswith("nearest"):
            ref, _ = reference(c)
            got = np.array(c["output"], dtype=np.float64).reshape(ref.shape)
            assert np.array_equal(got, ref), name
