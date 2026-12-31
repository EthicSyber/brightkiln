#!/usr/bin/env python3
"""Writes tests/assets/num/functions.txt: what the functions of `num::math` and `num::special` are at some points, for tests/num_functions.rs.

    python3 scripts/gen_num_reference.py [points for each function: 120]        # needs mpmath, for this script only

A line is a function, its arguments, the nearest f64 to the exact value (all as the hexadecimal bits of f64s), and how far the exact value is
from that f64, in units in its last place. Worked out with 50 digits or more; the points are random, from a fixed seed."""

import math
import os
import random
import struct
import sys

import mpmath as mp

mp.mp.dps = 50
R = random.Random(7)
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "assets", "num", "functions.txt")


def lg(lo, hi, neg=True):
    """Numbers of every size from 2^lo to 2^(hi + 1)."""

    def f():
        x = math.ldexp(R.uniform(1, 2), R.randint(lo, hi))
        return -x if neg and R.random() < 0.5 else x

    return f


def un(a, c):
    return lambda: R.uniform(a, c)


def mix(*fs):
    return lambda: R.choice(fs)()


M = mp.mpf


def big(f):  # enough digits for large arguments
    def g(x):
        with mp.workdps(400):
            return f(M(x))

    return g


def lngam(x):
    with mp.workdps(60):
        return mp.log(abs(mp.gamma(x))) if abs(x) < 1e5 else mp.loggamma(x).real


def lbeta(a, c):
    with mp.workdps(400 if max(a, c) > 1e30 else 100):
        a, c = M(a), M(c)
        return mp.loggamma(a) + mp.loggamma(c) - mp.loggamma(a + c)


def gq(a, x, up):
    with mp.workdps(60):
        a, x = M(a), M(x)
        if up:
            return mp.gammainc(a, x, mp.inf, regularized=True)
        return mp.gammainc(a, 0, x, regularized=True)


def binc(a, c, x):
    with mp.workdps(60):
        return mp.betainc(M(a), M(c), 0, M(x), regularized=True)


def near(c, s):
    return lambda: c + c * R.choice((-1, 1)) * 2.0 ** -R.uniform(1, s)


S = {
    "exp": (mp.exp, mix(un(-745, 709), lg(-60, 2), un(-745, -708))),
    "exp2": (lambda x: M(2) ** x, mix(un(-1074, 1023), lg(-60, 2))),
    "exp10": (lambda x: M(10) ** x, mix(un(-323, 308), lg(-60, 2))),
    "exp_m1": (mp.expm1, mix(un(-50, 700), lg(-60, 2), lg(-10, -3))),
    "ln": (mp.log, mix(lg(-1074, 1023, False), near(1.0, 50), un(0.5, 2))),
    "log2": (lambda x: mp.log(x) / mp.log(2), mix(lg(-1074, 1023, False), near(1.0, 50), un(0.5, 2))),
    "log10": (lambda x: mp.log(x) / mp.log(10), mix(lg(-1074, 1023, False), near(1.0, 50), un(0.5, 2))),
    "ln_1p": (mp.log1p, mix(lg(-60, 1023, False), un(-1, 1), lg(-60, -2))),
    "cbrt": (lambda x: mp.sign(x) * mp.cbrt(abs(x)), lg(-1074, 1023)),
    "sin": (big(mp.sin), mix(lg(-30, 1023), un(-10, 10), un(-1e6, 1e6))),
    "cos": (big(mp.cos), mix(lg(-30, 1023), un(-10, 10), un(-1e6, 1e6))),
    "tan": (big(mp.tan), mix(lg(-30, 1023), un(-10, 10), un(-1e6, 1e6))),
    "sin_pi": (mp.sinpi, mix(lg(-1060, 52), un(-5, 5))),
    "cos_pi": (mp.cospi, mix(lg(-60, 52), un(-5, 5))),
    "asin": (mp.asin, mix(un(-1, 1), lg(-60, -1), lambda: 1 - 2.0 ** -R.uniform(1, 53))),
    "acos": (mp.acos, mix(un(-1, 1), lg(-70, -1), lambda: 1 - 2.0 ** -R.uniform(1, 53), lambda: -1 + 2.0 ** -R.uniform(1, 53))),
    "atan": (mp.atan, mix(lg(-60, 70), un(-3, 3))),
    "sinh": (mp.sinh, mix(lg(-60, 8), un(-710, 710), un(-2, 2))),
    "cosh": (mp.cosh, mix(lg(-60, 8), un(-710, 710), un(-2, 2))),
    "tanh": (mp.tanh, mix(lg(-60, 4), un(-23, 23), un(-1, 1))),
    "asinh": (mp.asinh, mix(lg(-60, 1023), un(-3, 3))),
    "acosh": (mp.acosh, mix(lg(0, 1023, False), lambda: 1 + 2.0 ** -R.uniform(0, 52))),
    "atanh": (mp.atanh, mix(un(-1, 1), lg(-60, -1), lambda: 1 - 2.0 ** -R.uniform(1, 53))),
    "erf": (mp.erf, mix(un(-6, 6), lg(-1060, 1), un(-1, 1))),
    "erfc": (mp.erfc, mix(un(-6, 27), un(0, 27.2), lg(-60, 3))),
    "gamma": (mp.gamma, mix(un(0, 171.6), un(-20, 20), un(-184, 0), lg(-1020, 3))),
    "ln_gamma": (lngam, mix(un(0, 30), lg(-1070, 1000, False), un(-30, 0), near(1.0, 50), near(2.0, 50))),
    "pow": (
        lambda x, y: M(x) ** M(y),
        lambda: (lambda x: (x, R.uniform(-740, 709) / (math.log(x) or 1)))(
            R.choice((lg(-1074, 1023, False), near(1.0, 50), un(0.1, 20)))()
        ),
    ),
    "hypot": (
        lambda x, y: mp.hypot(M(x), M(y)),
        lambda: (lambda x: (x, x * lg(-60, 60)()) if abs(x) < 1e200 and abs(x) > 1e-200 else (x, x * R.uniform(0.1, 1)))(
            lg(-1000, 1022)()
        ),
    ),
    "atan2": (
        lambda y, x: mp.atan2(M(y), M(x)),
        lambda: (lambda x: (x, x * lg(-70, 70)()) if 1e-200 < abs(x) < 1e200 else (x, x * R.uniform(-1, 1)))(
            mix(lg(-1050, 1000), lg(-3, 3))()
        ),
    ),
    "beta": (
        lambda a, c: mp.exp(lbeta(a, c)),
        lambda: (
            lg(-990, 9, False)() if R.random() < 0.3 else R.uniform(0, 40),
            lg(-20, 60, False)() if R.random() < 0.3 else R.uniform(0, 300),
        ),
    ),
    "ln_beta": (
        lbeta,
        lambda: (
            (lg(-1060, 1020, False)(), lg(-1060, 1020, False)()) if R.random() < 0.5 else (R.uniform(0, 100), R.uniform(0, 100))
        ),
    ),
    "gamma_p": (
        lambda a, x: gq(a, x, 0),
        lambda: (lambda a: (a, a * R.uniform(0.01, 3)))(mix(lg(-20, 14, False), un(0, 30), un(0, 3), un(900, 3000))()),
    ),
    "gamma_q": (
        lambda a, x: gq(a, x, 1),
        lambda: (lambda a: (a, a * R.uniform(0.01, 3)))(mix(lg(-20, 14, False), un(0, 30), un(0, 3), un(900, 3000))()),
    ),
    "beta_inc": (
        binc,
        lambda: (lambda a, c: (a, c, min(0.999999, a / (a + c) * R.uniform(0.2, 1.8))))(
            mix(lg(-9, 8, False), un(0, 30))(), mix(lg(-9, 8, False), un(0, 30))()
        ),
    ),
}


def bits(x):
    return struct.pack(">d", x).hex()


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 120
    with open(OUT, "w") as out:
        for name, (exact, draw) in S.items():
            R.seed(name)
            done = 0
            while done < count:
                v = draw()
                v = v if isinstance(v, tuple) else (v,)
                try:
                    e = exact(*[M(x) for x in v])
                except mp.libmp.NoConvergence:
                    continue
                y = float(e)
                if not math.isfinite(y) or y == 0:
                    continue
                ulp = M(2) ** max(-1074, mp.frexp(e)[1] - 53)
                out.write(" ".join([name] + [bits(x) for x in v] + [bits(y), "%.4f" % float((e - M(y)) / ulp)]) + "\n")
                done += 1


if __name__ == "__main__":
    main()
