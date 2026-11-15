"""brightkiln's colour adjustments (Rust, ``imaging::adjust``) against an independent numpy reference.

examples/adjust_reference.rs runs every adjustment with fixed settings, in stored values and in linear light, over
three small images (float RGBA and float RGB holding sRGB-encoded values, and 8-bit RGBA, which goes through the
library's exact per-code tables), and writes inputs and results to JSON. Here the same adjustments are computed in
float64 from their written definitions: sRGB decoded and encoded with the exact curve for linear light, hue /
saturation / lightness through Python's ``colorsys`` (the same hexcone model), curves as Fritsch–Carlson monotone
cubics, white balance from Kim et al.'s Planckian fit and the sRGB matrix, and the automatic tools from histograms
counted with numpy (fully transparent pixels left out).

Tolerances: float images 2e-5 (the library computes in float32); 8-bit images one code (the reference is rounded
from float64, the library from float32).
"""
import colorsys
import json
import os
import shutil
import subprocess

import pytest

np = pytest.importorskip("numpy", reason="the adjustment reference needs numpy (pip install numpy)")

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")
F32_TOL = 2e-5
W709 = np.array([0.2126, 0.7152, 0.0722])


@pytest.fixture(scope="module")
def data(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    out = tmp_path_factory.mktemp("adjust_reference")
    subprocess.run([cargo, "run", "--quiet", "--example", "adjust_reference", "--", str(out)], cwd=ROOT, check=True)
    with open(out / "adjust.json") as f:
        return json.load(f)


def s2l(v):
    a = np.abs(v)
    r = np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)
    return np.sign(v) * r


def l2s(v):
    a = np.abs(v)
    r = np.where(a <= 0.0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - 0.055)
    return np.sign(v) * r


def spow(v, p):
    return np.sign(v) * np.abs(v) ** p


# --- the definitions -------------------------------------------------------------------------------------------


def level(v, lv, clip):
    ib, iw, g, ob, ow = lv
    if lv == [0.0, 1.0, 1.0, 0.0, 1.0]:
        return v
    t = (v - ib) / (iw - ib)
    if clip:
        t = np.clip(t, 0.0, 1.0)
    t = spow(t, 1.0 / g)
    return ob + t * (ow - ob)


IDENT = [0.0, 1.0, 1.0, 0.0, 1.0]


def levels(c, a, p, ctx):
    clip = p.get("clip", True)
    own = [p.get(k, IDENT) for k in ("red", "green", "blue")]
    for k in range(3):
        c[:, k] = level(level(c[:, k], own[k], clip), p.get("master", IDENT), clip)
    if a is not None:
        a = level(a, p.get("alpha", IDENT), clip)
    return c, a


def spline(points):
    x = np.array([q[0] for q in points], dtype=float)
    y = np.array([q[1] for q in points], dtype=float)
    n = len(x)
    d = np.diff(y) / np.diff(x)
    m = np.zeros(n)
    m[0], m[-1] = d[0], d[-1]
    for k in range(1, n - 1):
        m[k] = 0.0 if d[k - 1] * d[k] <= 0 else (d[k - 1] + d[k]) / 2
    for k in range(n - 1):
        if d[k] == 0:
            m[k] = m[k + 1] = 0.0
            continue
        al, be = m[k] / d[k], m[k + 1] / d[k]
        s = al * al + be * be
        if s > 9:
            t = 3 / np.sqrt(s)
            m[k], m[k + 1] = t * al * d[k], t * be * d[k]
    identity = all(q[0] == q[1] for q in points)

    def f(v):
        if identity:
            return v
        out = np.empty_like(v)
        for i, t in enumerate(v):
            if t <= x[0]:
                out[i] = y[0] + m[0] * (t - x[0])
            elif t >= x[-1]:
                out[i] = y[-1] + m[-1] * (t - x[-1])
            else:
                k = np.searchsorted(x, t, side="right") - 1
                h = x[k + 1] - x[k]
                s = (t - x[k]) / h
                out[i] = ((2 * s**3 - 3 * s**2 + 1) * y[k] + (s**3 - 2 * s**2 + s) * h * m[k]
                          + (-2 * s**3 + 3 * s**2) * y[k + 1] + (s**3 - s**2) * h * m[k + 1])
        return out

    return f


def curves(c, a, p, ctx):
    ident = [[0.0, 0.0], [1.0, 1.0]]
    master = spline(p.get("master", ident))
    for k, name in enumerate(("red", "green", "blue")):
        c[:, k] = master(spline(p.get(name, ident))(c[:, k]))
    if a is not None:
        a = spline(p.get("alpha", ident))(a)
    return c, a


def hsl(c, a, p, ctx):
    turn = (p["hue"] / 360.0) % 1.0
    out = np.empty_like(c)
    for i, (r, g, b) in enumerate(np.clip(c, 0, 1)):
        h, l, s = colorsys.rgb_to_hls(r, g, b)
        h = (h + turn) % 1.0
        s = min(max(s * p["saturation"], 0.0), 1.0)
        by = p["lightness"]
        l = l * (1 + by) if by < 0 else l + (1 - l) * by
        out[i] = colorsys.hls_to_rgb(h, l, s)
    return out, a


def vibrance(c, a, p, ctx):
    y = c @ W709
    s = np.clip(c.max(axis=1) - c.min(axis=1), 0, 1)
    k = 1 + p["amount"] * (1 - s)
    return y[:, None] + (c - y[:, None]) * k[:, None], a


def color_balance(c, a, p, ctx):
    y = c @ W709
    t = np.clip(y, 0, 1)[:, None]
    shift = ((1 - t) ** 2 * np.array(p["shadows"]) + 2 * t * (1 - t) * np.array(p["midtones"])
             + t**2 * np.array(p["highlights"]))
    c = c + shift
    if p["preserve"]:
        c = c + (y - c @ W709)[:, None]
    return c, a


def planck(t):
    if t <= 4000:
        x = -0.2661239e9 / t**3 - 0.2343589e6 / t**2 + 0.8776956e3 / t + 0.179910
    else:
        x = -3.0258469e9 / t**3 + 2.1070379e6 / t**2 + 0.2226347e3 / t + 0.240390
    if t <= 2222:
        y = -1.1063814 * x**3 - 1.34811020 * x**2 + 2.18555832 * x - 0.20219683
    elif t <= 4000:
        y = -0.9549476 * x**3 - 1.37418593 * x**2 + 2.09137015 * x - 0.16748867
    else:
        y = 3.0817580 * x**3 - 5.87338670 * x**2 + 3.75112997 * x - 0.37001483
    xyz = np.array([x / y, 1.0, (1 - x - y) / y])
    m = np.array([[3.2404542, -1.5371385, -0.4985314], [-0.9692660, 1.8760108, 0.0415560],
                  [0.0556434, -0.2040259, 1.0572252]])
    return m @ xyz


def white_balance(c, a, p, ctx):
    g = planck(p["target"]) / planck(p["temperature"])
    g = g / (W709 @ g)
    g[1] *= 1 - 0.5 * p["tint"]
    return c * g, a


def threshold(c, a, p, ctx):
    if p["per_channel"]:
        return np.where(c >= p["level"], 1.0, 0.0), a
    y = np.where(c @ W709 >= p["level"], 1.0, 0.0)
    return np.repeat(y[:, None], 3, axis=1), a


def posterize(c, a, p, ctx):
    n = p["levels"] - 1
    return np.floor(np.clip(c, 0, 1) * n + 0.5) / n, a


def greyscale(c, a, p, ctx):
    y = c @ np.array(p["weights"])
    return np.repeat(y[:, None], 3, axis=1), a


def channel_mixer(c, a, p, ctx):
    m = np.array(p["matrix"])
    ai = a if a is not None else np.ones(len(c))
    i = np.column_stack([c, ai, np.ones(len(c))])
    o = i @ m.T
    return o[:, :3], (o[:, 3] if a is not None else None)


# --- the automatic tools: histograms of the stored values ------------------------------------------------------


def bins_of(stored, ctx):
    """Bin indices of stored values, and the bin count."""
    if ctx["bits"] == 8:
        return np.rint(stored * 255).astype(int), 256
    return np.minimum((stored * 4096).astype(int), 4095), 4096


def bin_value(k, n, ctx, end):
    if ctx["bits"] == 8:
        return k / 255.0
    return (k + end) / n


def ends(counts, clip, ctx):
    n = counts.sum()
    lim = np.floor(clip * n)
    cum = np.cumsum(counts)
    lo = int(np.argmax(cum > lim))
    hi = len(counts) - 1 - int(np.argmax(np.cumsum(counts[::-1]) > lim))
    low, high = bin_value(lo, len(counts), ctx, 0), bin_value(hi, len(counts), ctx, 1)
    return (low, high) if high > low else None


def auto_level(c, a, p, ctx, joint):
    keep = ctx["counted"]
    hists = []
    for k in range(3):
        b, n = bins_of(ctx["stored"][keep, k], ctx)
        hists.append(np.bincount(b, minlength=n))
    lin = ctx["lin"]

    def lv(r):
        if r is None:
            return IDENT
        lo, hi = r
        if lin:
            lo, hi = s2l(np.array(lo)), s2l(np.array(hi))
        return [float(lo), float(hi), 1.0, 0.0, 1.0]

    if joint:
        return levels(c, a, {"master": lv(ends(sum(hists), p["clip"], ctx))}, ctx)
    q = {name: lv(ends(hists[k], p["clip"], ctx)) for k, name in enumerate(("red", "green", "blue"))}
    return levels(c, a, q, ctx)


def eq_table(counts):
    n = counts.sum()
    first = counts[np.nonzero(counts)[0][0]]
    if n == first:
        return None
    return np.maximum(np.cumsum(counts) - first, 0) / (n - first)


def equalize(c, a, p, ctx):
    keep = ctx["counted"]
    if p["by"] == "channel":
        for k in range(3):
            b, n = bins_of(ctx["stored"][keep, k], ctx)
            t = eq_table(np.bincount(b, minlength=n))
            if t is not None:
                c[:, k] = t[bins_of(ctx["stored"][:, k], ctx)[0]]
        return c, a
    y = c @ W709
    n = 256 if ctx["bits"] == 8 else 4096
    b = np.minimum((np.clip(y, 0, 1) * n).astype(int), n - 1)
    t = eq_table(np.bincount(b[keep], minlength=n))
    if t is None:
        return c, a
    return c + (t[b] - y)[:, None], a


OPS = {
    "brightness_contrast": lambda c, a, p, ctx: ((c - p["pivot"]) * p["contrast"] + p["pivot"] + p["brightness"], a),
    "exposure": lambda c, a, p, ctx: (c * 2.0 ** p["stops"] + p["offset"], a),
    "gamma": lambda c, a, p, ctx: (spow(c, 1.0 / p["gamma"]), a),
    "levels": levels,
    "levels_noclip": levels,
    "curves": curves,
    "hsl": hsl,
    "hsl_dark": hsl,
    "vibrance": vibrance,
    "color_balance": color_balance,
    "color_balance_free": color_balance,
    "white_balance": white_balance,
    "white_balance_warm": white_balance,
    "invert": lambda c, a, p, ctx: (1.0 - c, a),
    "threshold": threshold,
    "threshold_channels": threshold,
    "posterize": posterize,
    "greyscale": greyscale,
    "channel_mixer": channel_mixer,
    "set_alpha": lambda c, a, p, ctx: (c, np.full(len(c), p["value"])),
    "multiply_alpha": lambda c, a, p, ctx: (c, (a if a is not None else np.ones(len(c))) * p["factor"]),
    "auto_levels": lambda c, a, p, ctx: auto_level(c, a, p, ctx, False),
    "auto_contrast": lambda c, a, p, ctx: auto_level(c, a, p, ctx, True),
    "equalize": equalize,
    "equalize_luma": equalize,
}


def reference(img, case):
    px = np.array(img["px"], dtype=float).reshape(-1, 4)
    stored = px[:, :3].copy()
    a = px[:, 3].copy() if img["alpha"] else None
    lin = case["light"] == "linear"
    c = s2l(stored) if lin else stored.copy()
    counted = (a != 0) if a is not None else np.ones(len(c), dtype=bool)
    ctx = {"lin": lin, "bits": img["bits"], "stored": stored, "counted": counted}
    c, a = OPS[case["op"]](c, a, case["params"], ctx)
    if lin:
        c = l2s(c)
    out = np.column_stack([c, a if (a is not None and case["out_alpha"]) else np.ones(len(c))])
    if img["bits"] == 8:
        out = np.rint(np.clip(out, 0, 1) * 255)
    return out


def test_every_op_has_cases(data):
    ops = {c["op"] for c in data["cases"]}
    assert ops == set(OPS)
    # both lights, with and without alpha, floats and 8 bits
    assert {(c["light"], c["image"]) for c in data["cases"]} == {
        (lt, im) for lt in ("stored", "linear") for im in ("rgba_f32", "rgb_f32", "rgba8")}


@pytest.mark.parametrize("op", sorted(OPS))
def test_adjustment_matches_reference(data, op):
    for case in [c for c in data["cases"] if c["op"] == op]:
        img = data["images"][case["image"]]
        want = reference(img, case)
        got = np.array(case["out"], dtype=float).reshape(-1, 4)
        what = f'{op} {case["light"]} {case["image"]}'
        if img["bits"] == 8:
            got = np.rint(got * 255)
            assert np.abs(got - want).max() <= 1, what
        else:
            assert np.abs(got - want).max() <= F32_TOL, what
        # the case did something
        src = np.array(img["px"], dtype=float).reshape(-1, 4)
        assert not np.array_equal(np.array(case["out"]).reshape(-1, 4), src), what
