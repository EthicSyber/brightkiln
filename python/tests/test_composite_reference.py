"""brightkiln's blend modes and compositing (Rust, ``imaging::composite``) against an independent numpy reference.

examples/composite_reference.rs runs every blend mode (under over) and every Porter–Duff operator (under normal,
multiply and hue), and composites with a clipped offset, opacity and grey or colour masks, in stored values and in
linear light, over pairs of small images: float RGBA holding sRGB-encoded values a little outside 0..1, float RGB
(no alpha) as destination or source, 8-bit RGBA and float grey + alpha. It writes inputs and results to JSON. Here
the same results are computed in float64 from the written definitions: the W3C Compositing and Blending formulas
(separable modes, SetLum / SetSat / ClipColor with the given luma weights, soft light with its polynomial D), the
Porter–Duff factors, the mask as a coverage mix and divide as min(1, Cb / Cs).

Tolerances: float images 2e-5 (the library computes in float32), compared where the result's alpha is above 1e-4
(below it colour divided by alpha is ill-conditioned); 8-bit images one code.
"""
import json
import os
import shutil
import subprocess

import pytest

np = pytest.importorskip("numpy", reason="the compositing reference needs numpy (pip install numpy)")

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")
F32_TOL = 2e-5
W709 = np.array([0.2126, 0.7152, 0.0722])


@pytest.fixture(scope="module")
def data(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    out = tmp_path_factory.mktemp("composite_reference")
    subprocess.run([cargo, "run", "--quiet", "--example", "composite_reference", "--", str(out)], cwd=ROOT, check=True)
    with open(out / "composite.json") as f:
        return json.load(f)


def s2l(v):
    a = np.abs(v)
    return np.sign(v) * np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)


def l2s(v):
    a = np.abs(v)
    return np.sign(v) * np.where(a <= 0.0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - 0.055)


# --- blend functions (b: backdrop, s: source; arrays) ---------------------------------------------------------


def screen(b, s):
    return b + s - b * s


def hard_light(b, s):
    return np.where(s <= 0.5, b * 2 * s, screen(b, 2 * s - 1))


def soft_light(b, s):
    d = np.where(b <= 0.25, ((16 * b - 12) * b + 4) * b, np.sqrt(np.maximum(b, 0)))
    return np.where(s <= 0.5, b - (1 - 2 * s) * b * (1 - b), b + (2 * s - 1) * (d - b))


def dodge(b, s):
    with np.errstate(divide="ignore", invalid="ignore"):
        q = np.minimum(1, b / (1 - s))
    return np.where(b == 0, 0.0, np.where(s >= 1, 1.0, q))


def burn(b, s):
    with np.errstate(divide="ignore", invalid="ignore"):
        q = 1 - np.minimum(1, (1 - b) / s)
    return np.where(b >= 1, 1.0, np.where(s <= 0, 0.0, q))


def divide(b, s):
    with np.errstate(divide="ignore", invalid="ignore"):
        q = np.minimum(1, b / s)
    return np.where(s == 0, np.where(b > 0, 1.0, 0.0), q)


SEPARABLE = {
    "Normal": lambda b, s: s,
    "Multiply": lambda b, s: b * s,
    "Screen": screen,
    "Overlay": lambda b, s: hard_light(s, b),
    "Darken": np.minimum,
    "Lighten": np.maximum,
    "ColorDodge": dodge,
    "ColorBurn": burn,
    "HardLight": hard_light,
    "SoftLight": soft_light,
    "Difference": lambda b, s: np.abs(b - s),
    "Exclusion": lambda b, s: b + s - 2 * b * s,
    "Add": lambda b, s: b + s,
    "Subtract": lambda b, s: b - s,
    "Divide": divide,
}
CLAMPS = {"Overlay", "ColorDodge", "ColorBurn", "HardLight", "SoftLight", "Divide"}
NON_SEPARABLE = {"Hue", "Saturation", "Color", "Luminosity"}


def lum(c, w):
    return c @ w


def clip_color(c, w):
    c = c.copy()
    l = lum(c, w)[:, None]
    n = c.min(axis=1, keepdims=True)
    x = c.max(axis=1, keepdims=True)
    with np.errstate(divide="ignore", invalid="ignore"):
        lo = l + (c - l) * l / (l - n)
        c = np.where((n < 0) & (l > n), lo, c)
        hi = l + (c - l) * (1 - l) / (x - l)
        c = np.where((x > 1) & (x > l), hi, c)
    return c


def set_lum(c, l, w):
    return clip_color(c + (l - lum(c, w))[:, None], w)


def sat(c):
    return c.max(axis=1) - c.min(axis=1)


def set_sat(c, s):
    n = c.min(axis=1, keepdims=True)
    x = c.max(axis=1, keepdims=True)
    with np.errstate(divide="ignore", invalid="ignore"):
        r = (c - n) * s[:, None] / (x - n)
    return np.where(x > n, r, 0.0)


def non_separable(mode, b, s, w):
    if mode == "Hue":
        return set_lum(set_sat(s, sat(b)), lum(b, w), w)
    if mode == "Saturation":
        return set_lum(set_sat(b, sat(s)), lum(b, w), w)
    if mode == "Color":
        return set_lum(s, lum(b, w), w)
    return set_lum(b, lum(s, w), w)


def blend(mode, cb, cs, w):
    """B(Cb, Cs) on (n, colours) arrays."""
    if mode in NON_SEPARABLE:
        cb, cs = np.clip(cb, 0, 1), np.clip(cs, 0, 1)
        if cb.shape[1] == 1:
            return cs if mode == "Luminosity" else cb
        return non_separable(mode, cb, cs, w)
    if mode in CLAMPS:
        cb, cs = np.clip(cb, 0, 1), np.clip(cs, 0, 1)
    return SEPARABLE[mode](cb, cs)


def factors(op, a_s, a_b):
    one, zero = np.ones_like(a_s), np.zeros_like(a_s)
    return {
        "Clear": (zero, zero),
        "Source": (one, zero),
        "Destination": (zero, one),
        "Over": (one, 1 - a_s),
        "DestinationOver": (1 - a_b, one),
        "In": (a_b, zero),
        "DestinationIn": (zero, a_s),
        "Out": (1 - a_b, zero),
        "DestinationOut": (zero, 1 - a_s),
        "Atop": (a_b, 1 - a_s),
        "DestinationAtop": (1 - a_b, a_s),
        "Xor": (1 - a_b, 1 - a_s),
        "Lighter": (one, one),
    }[op]


def reference(case, images):
    """The expected result as (h, w, 4) straight stored RGBA (grey broadcast, alpha 1 without alpha)."""
    d, s = images[case["dst"]], images[case["src"]]
    W, H = d["w"], d["h"]
    D = np.array(d["px"], dtype=float).reshape(H, W, 4)
    S = np.array(s["px"], dtype=float).reshape(s["h"], s["w"], 4)
    out = D.copy()
    grey = d["grey"]
    nc = 1 if grey else 3
    lin = case["light"] == "linear"
    w = np.array(case["weights"], dtype=float)
    x0, y0 = case["x"], case["y"]
    for y in range(H):
        for x in range(W):
            sx, sy = x - x0, y - y0
            if not (0 <= sx < s["w"] and 0 <= sy < s["h"]):
                continue
            m = 1.0
            if case["mask"] is not None:
                mk = images[case["mask"]]
                mx, my = x - case["mx"], y - case["my"]
                if 0 <= mx < mk["w"] and 0 <= my < mk["h"]:
                    p = np.array(mk["px"][(my * mk["w"] + mx) * 4:][:4])
                    if case["channel"] == "Luma":
                        m = float(p[:3] @ w)
                    else:  # Auto on a grey mask, or Grey: Rec. 709 grey of the stored values
                        m = float(p[:3] @ W709)
                    m = min(max(m, 0.0), 1.0)
                else:
                    m = 0.0
            cb = D[y, x, :nc].copy()
            cs = S[sy, sx, :nc].copy()
            if grey and not s["grey"]:
                raise AssertionError("cases pair grey destinations with grey sources")
            if lin:
                cb, cs = s2l(cb), s2l(cs)
            a_b = min(max(D[y, x, 3], 0.0), 1.0) if d["alpha"] else 1.0
            a_s = (min(max(S[sy, sx, 3], 0.0), 1.0) if s["alpha"] else 1.0) * case["opacity"]
            bl = blend(case["blend"], cb[None, :], cs[None, :], w)[0]
            fa, fb = factors(case["op"], np.array(a_s), np.array(a_b))
            ao = fa * a_s + fb * a_b
            if case["op"] == "Lighter":
                ao = min(ao, 1.0)
            ao = m * ao + (1 - m) * a_b
            csp = a_s * ((1 - a_b) * cs + a_b * bl)
            cbp = a_b * cb
            co = m * (fa * csp + fb * cbp) + (1 - m) * cbp
            if not d["alpha"]:
                c = co
            elif ao > 1e-7:
                c = co / ao
            else:
                c = np.zeros(nc)
            if lin:
                c = l2s(c)
            out[y, x, :3] = c if nc == 3 else c[0]
            out[y, x, 3] = ao if d["alpha"] else 1.0
    return out


def test_cases(data):
    images = data["images"]
    cases = data["cases"]
    assert len(cases) > 400
    seen = set()
    for case in cases:
        d = images[case["dst"]]
        want = reference(case, images)
        got = np.array(case["out"], dtype=float).reshape(d["h"], d["w"], 4)
        if d["bits"] == 8:
            want = np.round(np.clip(want, 0, 1) * 255) / 255
            tol = 1 / 255 + 1e-6
        else:
            tol = F32_TOL
        ok = want[..., 3] > 1e-4
        diff = np.abs(got - want)
        diff[..., :3] *= ok[..., None]
        worst = diff.max()
        assert worst <= tol, f"{case['op']} {case['blend']} {case['dst']}<-{case['src']} {case['light']} " \
            f"x={case['x']} y={case['y']} mask={case['mask']}: off by {worst}"
        seen.add((case["op"], case["blend"]))
    assert len({b for _, b in seen}) == 19
    assert len({o for o, _ in seen}) == 13
