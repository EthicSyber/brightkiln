"""brightkiln's resampling (Rust, ``imaging::resample``) against an independent numpy/scipy reference.

examples/resample_reference.rs resizes fixed small images (every kernel; up, down, by 3.7 and mixed; sub-pixel source
windows reaching past every kind of edge; floats in linear light and 8-bit sRGB in linear or stored light; with and
without alpha) and writes inputs and results to JSON. Here the same resizes are computed in float64 from the kernels'
formulas (``np.sinc`` for Lanczos), with premultiplied alpha and the edge read as numpy padding gives it, and nearest
and bilinear upscaling are also checked against ``scipy.ndimage.map_coordinates``.

Tolerances: float images 1e-6 on premultiplied colour and on alpha (the library sums in float32); 8-bit images one
code (the reference is rounded from float64, the library from float32).

Affine transforms (``resample::transform``; affine.json) are checked the same way against a float64 reference built
from the same definitions: each output centre mapped back through the inverse matrix, the window ``k(e1)·k(e2)`` with
``e = B·d`` and ``B = V·min(S, 1)·Vᵀ`` from numpy's SVD of the linear part, kernel values read as the library's
table does (the nearest of 4096 steps per pixel for the cubics and Lanczos 3), and pixels whose window lies wholly
outside a colour edge set to that colour. Where nothing shrinks, nearest and bilinear are also checked against
``scipy.ndimage.affine_transform`` (order 0 and 1). Tolerances: float images 2e-5 on premultiplied values (windows
of up to a few hundred taps summed in float32), 8-bit images one code.

Perspectives (``resample::project``, 0.34 2d2; project.json) against the same reference made per pixel: each output
centre ``(x', y')`` mapped back through numpy's inverse of the 3 x 3 matrix to ``(X, Y, W)``, the edge colour where
``W <= 0`` (behind the horizon), else the source point ``(X / W, Y / W)`` and the footprint from the SVD of the forward
map's Jacobian there, ``J = W·[[a − g·x', b − h·x'], [d − g·y', e − h·y']]``, its singular values held between
1/128 and 1; a pixel is the edge colour when its window's box misses the image or the window mapped by ``J`` around
the output centre misses the quad of the image's mapped pixel centres; the same tolerances.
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
def reference_dir(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    out = tmp_path_factory.mktemp("resample_reference")
    subprocess.run([cargo, "run", "--quiet", "--example", "resample_reference", "--", str(out)], cwd=ROOT, check=True)
    return out


@pytest.fixture(scope="module")
def cases(reference_dir):
    with open(reference_dir / "resample.json") as f:
        return {c["name"]: c for c in json.load(f)}


@pytest.fixture(scope="module")
def project_cases(reference_dir):
    with open(reference_dir / "project.json") as f:
        return {c["name"]: c for c in json.load(f)}


@pytest.fixture(scope="module")
def affine_cases(reference_dir):
    with open(reference_dir / "affine.json") as f:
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


# ---- affine transforms ----

AFFINE_F32_TOL = 2e-5
STEPS = 4096


def table_kernel(sampler, x):
    """Kernel values as the library's 2D sampler reads them."""
    a = np.abs(x)
    if sampler == "bilinear":
        return np.maximum(0.0, 1.0 - a)
    if sampler == "box":
        return np.where(a < 0.5, 1.0, 0.0)
    idx = np.floor(a * STEPS + 0.5)
    return np.where(idx <= RADIUS[sampler] * STEPS, kernel(sampler, idx / STEPS), 0.0)


def footprint(m):
    """B = V·min(S, 1)·Vᵀ for the linear part of matrix m (source to output)."""
    return footprint_of(np.array([[m[0], m[1]], [m[3], m[4]]]))


def footprint_of(lin, lo=0.0):
    """B = V·min(max(S, lo), 1)·Vᵀ for a 2 x 2 linear map (source to output)."""
    _, s, vt = np.linalg.svd(lin)
    s = np.minimum(np.maximum(s, lo), 1.0)
    if (s == 1.0).all():
        return np.eye(2)  # V·I·Vᵀ, exactly
    return vt.T @ np.diag(s) @ vt


def convex_apart(p, q):
    """Whether two convex quads (corners in order) are apart: some edge's normal separates them."""
    def along(a, b):
        for k in range(4):
            (x0, y0), (x1, y1) = a[k], a[(k + 1) % 4]
            n = np.array([y1 - y0, x0 - x1])
            pa, pb = np.array(a) @ n, np.array(b) @ n
            if pa.max() < pb.min() or pb.max() < pa.min():
                return True
        return False
    return along(p, q) or along(q, p)


def inverse(m):
    a, b, c, d, e, f = m
    inv = np.linalg.inv(np.array([[a, b, c], [d, e, f], [0.0, 0.0, 1.0]]))
    return inv[:2]


def affine_source(c):
    """The source as working floats (straight and premultiplied), the edge colour, and a reader through the edge."""
    w, h = c["w"], c["h"]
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
    return px, stored, colour, linear


def affine_reference(c):
    """The transform in float64: straight RGBA in the working space (and whether that is linear)."""
    w, h = c["w"], c["h"]
    fx, fy, fw, fh = c["frame"]
    px, stored, colour, linear = affine_source(c)
    edge = c["edge"]
    pm = premultiplied(px)
    inv = inverse(c["m"])
    out = np.zeros((fh, fw, 4))
    if c["sampler"] == "nearest":
        c_stored = None if colour is None else (np.zeros(4) if edge == "transparent" else np.array(edge, float))
        for j in range(fh):
            for i in range(fw):
                sx, sy = inv @ np.array([fx + i + 0.5, fy + j + 0.5, 1.0])
                iy, ix = edge_index(int(np.floor(sy)), h, edge), edge_index(int(np.floor(sx)), w, edge)
                out[j, i] = c_stored if iy is None or ix is None else stored[iy, ix]
        return out, False
    b = footprint(c["m"])
    bi = np.linalg.inv(b)
    r = 0.5 if c["sampler"] == "box" else RADIUS[c["sampler"]]
    rx, ry = r * (abs(bi[0, 0]) + abs(bi[0, 1])), r * (abs(bi[1, 0]) + abs(bi[1, 1]))
    pc = None if colour is None else premultiplied(colour[None, :])[0]

    def read(ky, kx):
        iy, ix = edge_index(ky, h, edge), edge_index(kx, w, edge)
        return pc if iy is None or ix is None else pm[iy, ix]

    for j in range(fh):
        for i in range(fw):
            sx, sy = inv @ np.array([fx + i + 0.5, fy + j + 0.5, 1.0])
            cx, cy = sx - 0.5, sy - 0.5
            kx0, kx1 = int(np.ceil(cx - rx)), int(np.floor(cx + rx))
            ky0, ky1 = int(np.ceil(cy - ry)), int(np.floor(cy + ry))
            if colour is not None and (kx1 < 0 or ky1 < 0 or kx0 >= w or ky0 >= h):
                out[j, i] = colour
                continue
            ks, ls = np.arange(kx0, kx1 + 1), np.arange(ky0, ky1 + 1)
            dx, dy = np.meshgrid(ks - cx, ls - cy)
            wts = table_kernel(c["sampler"], b[0, 0] * dx + b[0, 1] * dy) * table_kernel(
                c["sampler"], b[1, 0] * dx + b[1, 1] * dy
            )
            if wts.sum() <= 0:
                v = read(int(np.floor(sy)), int(np.floor(sx)))
            else:
                src = np.array([[read(l, k) for k in ks] for l in ls])
                v = np.einsum("lk,lkc->c", wts, src) / wts.sum()
            a = v[3]
            out[j, i, :3] = v[:3] / a if a > 1e-7 else 0.0
            out[j, i, 3] = a
    return out, linear


def affine_compare(c, ref, linear, tol=AFFINE_F32_TOL):
    fh, fw = c["frame"][3], c["frame"][2]
    got = np.array(c["output"], dtype=np.float64).reshape(fh, fw, 4)
    if c["depth"] == "u8":
        want = ref.copy()
        if linear:
            want[..., :3] = linear_to_srgb(want[..., :3])
        want = np.round(np.clip(want, 0, 1) * 255)
        diff = np.abs(np.round(got * 255) - want)
        assert diff.max() <= 1, f"{c['name']}: off by up to {diff.max()} codes"
    else:
        diff = np.abs(premultiplied(got) - premultiplied(ref))
        assert diff.max() <= tol, f"{c['name']}: off by {diff.max():.3g}"


def test_every_affine_case_matches_the_reference(affine_cases):
    assert len(affine_cases) >= 6 * (14 + 18 + 4)
    for c in affine_cases.values():
        ref, linear = affine_reference(c)
        affine_compare(c, ref, linear)


def test_affine_nearest_is_an_exact_pick(affine_cases):
    for name, c in affine_cases.items():
        if name.startswith("nearest"):
            ref, _ = affine_reference(c)
            got = np.array(c["output"], dtype=np.float64).reshape(ref.shape)
            assert np.array_equal(got, ref), name


def test_the_affine_cases_cover_what_they_claim(affine_cases):
    # shrinking widens the window; the squash and diagonal shear stretch it off the axes; frames reach past
    # every edge; some pixels lie wholly outside the image (set to the edge colour exactly)
    b = footprint(affine_cases["lanczos3_shrink"]["m"])
    assert np.allclose(b, 0.4 * np.eye(2))
    for name in ("lanczos3_squash", "lanczos3_diag"):
        b = footprint(affine_cases[name]["m"])
        assert abs(b[0, 1]) > 0.05, name
        assert np.linalg.eigvalsh(b).min() < 0.5, name
    assert np.allclose(footprint(affine_cases["lanczos3_grow"]["m"]), np.eye(2))
    c = affine_cases["lanczos3_rot17_wrap"]
    assert c["frame"][0] < -4 and c["frame"][2] > c["w"] + 8
    c = affine_cases["lanczos3_rot17_alpha"]
    out = np.array(c["output"]).reshape(-1, 4)
    assert (out[:, 3] == 0).sum() > 4 and ((out[:, 3] > 0) & (out[:, 3] < 1)).sum() > 4
    c = affine_cases["lanczos3_rot17_constant"]
    out = np.array(c["output"]).reshape(-1, 4)
    assert (np.abs(out - np.array(c["edge"])) < 1e-6).all(axis=1).sum() > 20


SCIPY_MODES = {"clamp": "nearest", "reflect": "reflect", "mirror": "mirror", "wrap": "grid-wrap",
               "transparent": "grid-constant"}


def scipy_affine(c, order):
    """The transform through scipy.ndimage.affine_transform (centre-based indices, arrays indexed [y, x])."""
    w, h = c["w"], c["h"]
    fx, fy, fw, fh = c["frame"]
    px = np.array(c["input"], dtype=np.float64).reshape(h, w, 4)
    inv = inverse(c["m"])
    # input index = inv·(o + frame + 0.5) − 0.5 for output index o, in (x, y); scipy wants (y, x)
    mat = np.array([[inv[1, 1], inv[1, 0]], [inv[0, 1], inv[0, 0]]])
    base = inv @ np.array([fx + 0.5, fy + 0.5, 1.0]) - 0.5
    offset = np.array([base[1], base[0]])
    pm = premultiplied(px) if order else px
    mode = SCIPY_MODES[c["edge"]]
    out = np.stack(
        [scipy_ndimage.affine_transform(pm[..., k], mat, offset=offset, output_shape=(fh, fw), order=order,
                                        mode=mode, cval=0.0) for k in range(4)], -1)
    if order:
        a = out[..., 3:4]
        out[..., :3] = np.where(a > 1e-7, out[..., :3] / np.where(a > 1e-7, a, 1), 0)
    return out


@pytest.mark.parametrize("sampler,order", [("nearest", 0), ("bilinear", 1)])
def test_affine_matches_scipy_where_nothing_shrinks(affine_cases, sampler, order):
    names = [f"{sampler}_{m}{a}" for m in ("rot17", "rotm40", "grow") for a in ("", "_alpha")]
    names += [f"{sampler}_{m}_{e}" for m in ("rot17", "grow") for e in SCIPY_MODES]
    for name in names:
        c = affine_cases[name]
        if order:
            affine_compare(c, scipy_affine(c, order), False)
        else:
            got = np.array(c["output"], dtype=np.float64).reshape(c["frame"][3], c["frame"][2], 4)
            assert np.array_equal(got, scipy_affine(c, order)), name


# ---- perspectives (0.34 2d2) ----


def projective_reference(c):
    """The perspective in float64 per pixel: straight RGBA in the working space (and whether that is linear)."""
    w, h = c["w"], c["h"]
    fx, fy, fw, fh = c["frame"]
    px, stored, colour, linear = affine_source(c)
    edge = c["edge"]
    pm = premultiplied(px)
    a, b, cc, d, e, f, g, hh, i = c["m"]
    m3 = np.array([[a, b, cc], [d, e, f], [g, hh, i]])
    inv = np.linalg.inv(m3)
    out = np.zeros((fh, fw, 4))
    alt = out if c["sampler"] != "nearest" else np.zeros((fh, fw, 4))
    alt2 = out if c["sampler"] != "nearest" else np.zeros((fh, fw, 4))
    pc = None if colour is None else premultiplied(colour[None, :])[0]
    c_stored = None if colour is None else (np.zeros(4) if edge == "transparent" else np.array(edge, float))

    def read(ky, kx):
        iy, ix = edge_index(ky, h, edge), edge_index(kx, w, edge)
        return pc if iy is None or ix is None else pm[iy, ix]

    r = 0.5 if c["sampler"] in ("box", "nearest") else RADIUS[c["sampler"]]

    def mapped(x, y):
        p = m3 @ np.array([x, y, 1.0])
        return p[:2] / p[2]

    quad = [mapped(0.5, 0.5), mapped(w - 0.5, 0.5), mapped(w - 0.5, h - 0.5), mapped(0.5, h - 0.5)]
    for j in range(fh):
        for k in range(fw):
            ox, oy = fx + k + 0.5, fy + j + 0.5
            x, y, ww = inv @ np.array([ox, oy, 1.0])
            if ww <= 0:
                out[j, k] = colour if c["sampler"] != "nearest" else c_stored
                alt[j, k] = alt2[j, k] = out[j, k]
                continue
            sx, sy = x / ww, y / ww
            if c["sampler"] == "nearest":
                def pick(px_, py_):
                    iy, ix = edge_index(int(np.floor(py_)), h, edge), edge_index(int(np.floor(px_)), w, edge)
                    return c_stored if iy is None or ix is None else stored[iy, ix]
                out[j, k] = pick(sx, sy)
                # a centre within rounding of a pixel border may pick either side (the inverses round apart)
                near = lambda v, d: v + d if abs(v - round(v)) < 1e-7 else v
                alt[j, k] = pick(near(sx, -1e-7), near(sy, -1e-7))
                alt2[j, k] = pick(near(sx, 1e-7), near(sy, 1e-7))
                continue
            jac = ww * np.array([[a - g * ox, b - hh * ox], [d - g * oy, e - hh * oy]])
            bb = footprint_of(jac, 1.0 / 128)
            bi = np.linalg.inv(bb)
            rx, ry = r * (abs(bi[0, 0]) + abs(bi[0, 1])), r * (abs(bi[1, 0]) + abs(bi[1, 1]))
            cx, cy = sx - 0.5, sy - 0.5
            kx0, kx1 = int(np.ceil(cx - rx)), int(np.floor(cx + rx))
            ky0, ky1 = int(np.ceil(cy - ry)), int(np.floor(cy + ry))
            if colour is not None:
                win = [np.array([ox, oy]) + jac @ (bi @ np.array(u)) for u in ((r, r), (r, -r), (-r, -r), (-r, r))]
                if kx1 < 0 or ky1 < 0 or kx0 >= w or ky0 >= h or convex_apart(win, quad):
                    out[j, k] = colour
                    continue
            ks, ls = np.arange(kx0, kx1 + 1), np.arange(ky0, ky1 + 1)
            dx, dy = np.meshgrid(ks - cx, ls - cy)
            wts = table_kernel(c["sampler"], bb[0, 0] * dx + bb[0, 1] * dy) * table_kernel(
                c["sampler"], bb[1, 0] * dx + bb[1, 1] * dy
            )
            if wts.sum() <= 0:
                v = read(int(np.floor(sy)), int(np.floor(sx)))
            else:
                src = np.array([[read(l, q) for q in ks] for l in ls])
                v = np.einsum("lk,lkc->c", wts, src) / wts.sum()
            al = v[3]
            out[j, k, :3] = v[:3] / al if al > 1e-7 else 0.0
            out[j, k, 3] = al
    if c["sampler"] == "nearest":
        return (out, alt, alt2), False
    return out, linear


def test_every_projective_case_matches_the_reference(project_cases):
    assert len(project_cases) >= 6 * (10 + 6 + 4 + 2)
    for c in project_cases.values():
        ref, linear = projective_reference(c)
        if c["sampler"] == "nearest":
            ref, alt, alt2 = ref
            got = np.array(c["output"], dtype=np.float64).reshape(ref.shape)
            same = (got == ref).all(axis=2) | (got == alt).all(axis=2) | (got == alt2).all(axis=2)
            assert same.all(), f"{c['name']}: {(~same).sum()} picks differ"
        else:
            affine_compare(c, ref, linear)


def test_the_projective_cases_cover_what_they_claim(project_cases):
    # the footprint changes across the image; the far quad's frame reaches behind its horizon; near the corner
    # quad's far corner a window is held at the stretch bound
    c = project_cases["lanczos3_keystone"]
    a, b, cc, d, e, f, g, hh, i = c["m"]
    assert abs(g) + abs(hh) > 1e-3
    c = project_cases["lanczos3_far_transparent"]
    inv = np.linalg.inv(np.array(c["m"]).reshape(3, 3))
    fx, fy, fw, fh = c["frame"]
    behind = sum((inv @ np.array([fx + k + 0.5, fy + j + 0.5, 1.0]))[2] <= 0 for j in range(fh) for k in range(fw))
    assert behind > 0
    out = np.array(c["output"]).reshape(-1, 4)
    assert (out[:, 3] == 0).sum() > behind
    c = project_cases["lanczos3_corner_transparent"]
    a, b, cc, d, e, f, g, hh, i = c["m"]
    inv = np.linalg.inv(np.array(c["m"]).reshape(3, 3))
    fx, fy, fw, fh = c["frame"]
    held = 0
    for j in range(fh):
        for k in range(fw):
            ox, oy = fx + k + 0.5, fy + j + 0.5
            ww = (inv @ np.array([ox, oy, 1.0]))[2]
            if ww > 0:
                jac = ww * np.array([[a - g * ox, b - hh * ox], [d - g * oy, e - hh * oy]])
                held += np.linalg.svd(jac)[1].min() < 1.0 / 128
    assert held > 0
