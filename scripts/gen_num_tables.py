#!/usr/bin/env python3
"""Writes src/num/tables.rs: the tables and coefficients of the basic functions (`num::math` and `num::special`).

    python3 scripts/gen_num_tables.py        # needs mpmath (pip install mpmath), for this script only

Every number is worked out here from its definition, at 80 digits. A pair (hi, lo) is a number as the nearest f64 and what is
left, so about 32 digits. The file is committed; run this only to change a table."""

import os

import mpmath as mp

mp.mp.dps = 80
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src", "num", "tables.rs")
lines = []


def f(x):
    return repr(float(x))


def pair(x):
    x = mp.mpf(x)
    hi = float(x)
    return hi, float(x - mp.mpf(hi))


def dd(x):
    return "Dd { hi: %r, lo: %r }" % pair(x)


def const(doc, name, ty, value):
    lines.append(f"/// {doc}\npub(super) const {name}: {ty} = {value};")


def table(doc, name, ty, rows):
    lines.append(f"/// {doc}\npub(super) static {name}: [{ty}; {len(rows)}] = [\n    " + ",\n    ".join(rows) + ",\n];")


def cut(x, bits):
    """The leading `bits` bits of x, exactly, and the rest."""
    m, e = mp.frexp(x)
    top = mp.floor(m * mp.mpf(2) ** bits) * mp.mpf(2) ** (e - bits)
    return top, x - top


def parts(x, sizes):
    """x as f64s of so many bits each, then an f64 with what is left."""
    out = []
    for s in sizes:
        top, x = cut(x, s)
        out.append(float(top))
    return "[" + ", ".join(map(repr, out + [float(x)])) + "]"


def cheb(fun, a, b, n):
    """Coefficients (lowest first) of the polynomial of degree n in t = (x - c) / h that is closest to fun on [a, b] at Chebyshev's points."""
    c, h = (a + b) / 2, (b - a) / 2
    ts = [mp.cos(mp.pi * (2 * k + 1) / (2 * n + 2)) for k in range(n + 1)]
    m = mp.matrix(n + 1, n + 1)
    y = mp.matrix(n + 1, 1)
    for i, t in enumerate(ts):
        y[i] = fun(c + h * t)
        for j in range(n + 1):
            m[i, j] = t**j
    return list(mp.lu_solve(m, y))


# exp: 2^(j/128)
const(
    "ln 2 / 128, in parts whose products with a whole number under 2^20 are exact.",
    "LN2_128",
    "[f64; 3]",
    parts(mp.ln(2) / 128, (32, 32)),
)
table("2^(j/128).", "EXP2", "Dd", [dd(mp.mpf(2) ** (mp.mpf(j) / 128)) for j in range(128)])

# ln: z from 0.703125 in steps of 1/256; c is about 1/z with 12 bits
rows = []
for j in range(184):
    z = mp.mpf("0.703125") + mp.mpf(j) / 256
    c = mp.nint(2048 / z) / 2048
    rows.append(f"({f(c)}, {dd(-mp.ln(c))})")
table("(c, -ln c) with c near 1/z and short, for z = 0.703125 + j/256.", "LN", "(f64, Dd)", rows)
const("ln 2, its first part short enough for exact products with exponents.", "LN2_PARTS", "[f64; 2]", parts(mp.ln(2), (40,)))
const("ln 2.", "LN2", "Dd", dd(mp.ln(2)))
const("1 / ln 2.", "LOG2_E", "Dd", dd(1 / mp.ln(2)))
const("1 / ln 10.", "LOG10_E", "Dd", dd(1 / mp.ln(10)))
const("ln 10.", "LN10", "Dd", dd(mp.ln(10)))
const("1/3.", "THIRD", "Dd", dd(mp.mpf(1) / 3))

# sin and cos
const(
    "pi/2, in parts whose products with a whole number under 2^20 are exact.",
    "PIO2_PARTS",
    "[f64; 4]",
    parts(mp.pi / 2, (33, 33, 33)),
)
const("pi/2.", "PIO2", "Dd", dd(mp.pi / 2))
const("pi.", "PI", "Dd", dd(mp.pi))
table(
    "(sin, cos) of j/64.",
    "SIN_COS",
    "(Dd, Dd)",
    [f"({dd(mp.sin(mp.mpf(j) / 64))}, {dd(mp.cos(mp.mpf(j) / 64))})" for j in range(52)],
)
mp.mp.prec = 1600
bits = int(mp.floor(2 / mp.pi * mp.mpf(2) ** 1408))
mp.mp.dps = 80
table(
    "The bits of 2/pi after the point, 64 to a number.",
    "TWO_OVER_PI",
    "u64",
    [
        "0x" + "_".join(f"{(bits >> (1408 - 64 * (i + 1))) & (2**64 - 1):016X}"[k : k + 4] for k in range(0, 16, 4))
        for i in range(22)
    ],
)
table("atan of j/64.", "ATAN", "Dd", [dd(mp.atan(mp.mpf(j) / 64)) for j in range(65)])

# the error function
g = lambda z: (mp.erf(mp.sqrt(z)) / mp.sqrt(z)) if z else 2 / mp.sqrt(mp.pi)
# (as a series in z = x^2: the exact coefficients)
co = [(-1) ** n * 2 / (mp.sqrt(mp.pi) * mp.factorial(n) * (2 * n + 1)) for n in range(14)]
const("erf(x) / x at 0: 2 / sqrt(pi).", "ERF0", "Dd", dd(co[0]))
table("The rest of erf(x) / x as a series in x^2.", "ERF", "f64", [f(c) for c in co[1:]])
erfcx = lambda x: mp.exp(x * x) * mp.erfc(x)
rows = []
for e in range(-1, 5):
    for i in range(8):
        a, b = mp.mpf(2) ** e * (1 + mp.mpf(i) / 8), mp.mpf(2) ** e * (1 + mp.mpf(i + 1) / 8)
        c = cheb(erfcx, a, b, 11)
        rows.append(f"({dd(c[0])}, [{', '.join(f(x) for x in c[1:])}])")
table(
    "e^(x^2) erfc(x) from 0.5 to 32, eight pieces to each power of two, in t from -1 to 1 on each.",
    "ERFCX",
    "(Dd, [f64; 11])",
    rows,
)

# the gamma function
const("ln(2 pi) / 2.", "HALF_LN_2PI", "Dd", dd(mp.ln(2 * mp.pi) / 2))
table(
    "Stirling's series: B(2k) / (2k (2k - 1)).",
    "STIRLING",
    "f64",
    [f(mp.bernoulli(2 * k) / (2 * k * (2 * k - 1))) for k in range(1, 12)],
)
const("Euler's constant.", "EULER", "Dd", dd(mp.euler))
table(
    "ln gamma(1 + t) / t^2 as a series in t: (-1)^k zeta(k) / k from k = 2.",
    "LN_GAMMA1",
    "f64",
    [f((-1) ** k * mp.zeta(k) / k) for k in range(2, 14)],
)


# Temme's expansion of the incomplete gamma functions: C_k(eta) as series in eta, from
#   eta^2 / 2 = mu - ln(1 + mu),  C_0 = 1/mu - 1/eta,  eta C_k = C'_{k-1} + g_k eta / mu
def temme(count, terms):
    n = terms + 2 * count + 4
    # mu as a series in eta: mu mu' = eta (1 + mu)
    m = [mp.mpf(0), mp.mpf(1)]
    for k in range(2, n + 2):
        # the coefficient of eta^k in mu mu' - eta - eta mu is 0; mu' has k+... solved for m[k]
        s = m[k - 1] - sum(m[i] * (k + 1 - i) * m[k + 1 - i] for i in range(2, k))
        m.append(s / (k + 1))
    # eta / mu
    q = [mp.mpf(1)]
    for k in range(1, n + 1):
        q.append(-sum(m[i + 1] * q[k - i] for i in range(1, k + 1)))
    # the coefficients of gamma's asymptotic series, signs alternating: exp(-S(-1/a)) = 1/G*(a)-like
    s = {2 * k - 1: mp.bernoulli(2 * k) / (2 * k * (2 * k - 1)) for k in range(1, 12)}
    gs = [mp.mpf(1)]
    for k in range(1, count):
        gs.append(sum(i * s.get(i, 0) * gs[k - i] for i in range(1, k + 1)) / k)
    gk = [(-1) ** k * x for k, x in enumerate(gs)]
    c = [q[1:]]
    for k in range(1, count):
        prev = c[-1]
        d = [(i + 1) * prev[i + 1] for i in range(len(prev) - 1)]
        full = [d[i] + gk[k] * q[i] for i in range(min(len(d), len(q)))]
        assert abs(full[0]) < mp.mpf(10) ** -60, full[0]
        c.append(full[1:])
    return [x[:terms] for x in c]


table(
    "Temme's C_k(eta), lowest power first.",
    "TEMME",
    "[f64; 26]",
    ["[" + ", ".join(f(x) for x in r) + "]" for r in temme(8, 26)],
)

with open(OUT, "w") as out:
    out.write(
        "// Generated by scripts/gen_num_tables.py: do not edit.\n//! Tables of the basic functions.\n\nuse super::dd::Dd;\n\n"
    )
    out.write("\n\n".join(lines) + "\n")
