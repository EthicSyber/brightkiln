#!/usr/bin/env python3
"""Writes tests/assets/num/distributions.txt: densities and chances of the distributions of `num::stats`, for tests/num_stats.rs.

    python3 scripts/gen_num_stats_reference.py [points for each distribution: 60]        # needs mpmath, for this script only

A line is a distribution, its two parameters, a place, and there the density, the chance of that or less, and the chance of more: the nearest
f64s to the exact values (all numbers as the hexadecimal bits of f64s). Worked out with 60 digits or more; the points are random, from a fixed
seed."""

import math
import os
import random
import struct
import sys

import mpmath as mp

mp.mp.dps = 60
R = random.Random(11)
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "assets", "num", "distributions.txt")
M = mp.mpf


def size(lo, hi):
    return math.exp(R.uniform(math.log(lo), math.log(hi)))


def lower(a, x):
    # (the series, where the other way would lose digits)
    if x < a + 1:
        term = total = 1 / a
        n = a
        while term > total * mp.eps:
            n += 1
            term *= x / n
            total += term
        p = total * mp.exp(a * mp.log(x) - x - mp.loggamma(a)) if x > 0 else M(0)
        return p, 1 - p
    q = mp.gammainc(a, x, mp.inf, regularized=True)
    return 1 - q, q


def gam(a, x):
    pdf = mp.exp((a - 1) * mp.log(x) - x - mp.loggamma(a))
    return (pdf, *lower(a, x))


def beta(a, b, x, y):
    lb = mp.loggamma(a) + mp.loggamma(b) - mp.loggamma(a + b)
    front = mp.exp(a * mp.log(x) + b * mp.log(y) - lb)

    def side(a, b, x):  # a series of positive terms: front / a * sum of (a + b)_n / (a + 1)_n x^n
        term = total = M(1)
        n = 0
        while term > total * mp.eps or (a + b + n) * x > a + 1 + n:
            term *= (a + b + n) / (a + 1 + n) * x
            total += term
            n += 1
        return front / a * total

    if x < a / (a + b):
        p = side(a, b, x)
        q = 1 - p
    else:
        q = side(b, a, y)
        p = 1 - q
    return front, p, q


def normal(m, s, x):
    z = (M(x) - m) / s
    return mp.npdf(z) / s, mp.erfc(-z / mp.sqrt(2)) / 2, mp.erfc(z / mp.sqrt(2)) / 2


def gamma(k, s, x):
    f, p, q = gam(M(k), M(x) / s)
    return f / s, p, q


def betad(a, b, x):
    x = M(x)
    f, p, q = beta(M(a), M(b), x, 1 - x)
    return f / x / (1 - x), p, q


def student(n, _, x):
    n, x = M(n), M(x)
    f = mp.exp(mp.loggamma((n + 1) / 2) - mp.loggamma(n / 2) - (n + 1) / 2 * mp.log1p(x * x / n)) / mp.sqrt(n * mp.pi)
    tail = beta(n / 2, M(1) / 2, n / (n + x * x), x * x / (n + x * x))[1] / 2 if x else M(1) / 2
    return (f, 1 - tail, tail) if x > 0 else (f, tail, 1 - tail)


def fisher(a, b, x):
    a, b, x = M(a), M(b), M(x)
    f, p, q = beta(a / 2, b / 2, a * x / (a * x + b), b / (a * x + b))
    return f / x, p, q


def binomial(n, p, k):
    p, n, k = M(p), int(n), int(k)
    f = mp.exp(mp.loggamma(n + 1) - mp.loggamma(k + 1) - mp.loggamma(n - k + 1) + k * mp.log(p) + (n - k) * mp.log1p(-p))
    if k == n:
        return f, M(1), M(0)
    above = beta(M(k + 1), M(n - k), p, 1 - p)
    return f, above[2], above[1]


def poisson(m, _, k):
    m, k = M(m), int(k)
    f = mp.exp(k * mp.log(m) - m - mp.loggamma(k + 1))
    p, q = lower(M(k + 1), m)
    return f, q, p


def around(mean, sd, low=0.0, high=math.inf):
    """Mostly near the middle, some far out."""
    for _ in range(100):
        x = mean + sd * R.gauss(0, 1) * R.choice((1, 1, 3, 8))
        if low < x < high:
            return x
    return min(mean, high / 2) if mean > low else low + sd


def draw(name):
    if name == "normal":
        a, b = R.uniform(-10, 10) * size(1e-3, 1e3), size(1e-3, 1e3)
        return a, b, around(a, b, -math.inf)
    if name == "gamma":
        a, b = size(0.02, 2e4), size(1e-3, 1e3)
        return a, b, R.choice((around(a * b, a**0.5 * b), size(1e-3, 3) * a * b))
    if name == "beta":
        a, b = size(0.02, 5e3), size(0.02, 5e3)
        m = a / (a + b)
        return a, b, R.choice((around(m, (m * (1 - m) / (a + b + 1)) ** 0.5, 0, 1), R.random()))
    if name == "student_t":
        return size(0.2, 1e5), 0.0, R.choice((-1, 1)) * size(1e-3, 200)
    if name == "f":
        return size(0.2, 1e4), size(0.2, 1e4), size(0.01, 30)
    if name == "binomial":
        n, p = int(size(1, 1e5)), R.choice((R.random(), size(1e-6, 0.5)))
        return float(n), p, float(min(n, max(0, round(around(n * p, (n * p * (1 - p)) ** 0.5 + 0.5, -1, n + 1)))))
    m = size(1e-3, 3e4)
    return m, 0.0, float(round(around(m, m**0.5 + 0.5, -0.4)))


def bits(x):
    return struct.pack(">d", x).hex()


D = {"normal": normal, "gamma": gamma, "beta": betad, "student_t": student, "f": fisher, "binomial": binomial, "poisson": poisson}
if __name__ == "__main__":
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 60
    with open(OUT, "w", encoding="ascii", newline="\n") as out:
        for name, exact in D.items():
            for _ in range(count):
                a, b, x = draw(name)
                out.write(" ".join([name, *map(bits, (a, b, x)), *(bits(float(v)) for v in exact(a, b, x))]) + "\n")
