#!/usr/bin/env python3
"""Generates src/audio/effects_reference.rs: reference responses of the mixer's filters, computed with scipy.signal.

Each case is a filter kind, a frequency, a Q, a gain and a sample rate. For each, this script designs the digital filter
with scipy, *not* with brightkiln's formulas, and stores its first 64 samples of impulse response (scipy.signal.lfilter
on a unit impulse), its first 64 samples of step response, and its magnitude in dB at a few frequencies
(scipy.signal.freqz). The Rust tests run brightkiln's filter on the same input and must agree.

How each kind is designed here:
- low-pass and high-pass with Q = 1/sqrt(2): scipy.signal.butter (a 2nd-order Butterworth, bilinear and prewarped);
- band-pass and notch: scipy.signal.iirpeak and iirnotch. scipy defines their width from a bandwidth bw = w0 / Q with
  beta = tan(bw / 2); the cookbook's Q gives alpha = sin(w0) / (2 Q). The two are the same filter when beta = alpha, so
  the Q handed to scipy is w0 / (2 atan(alpha));
- everything else: the cookbook's analog prototype H(s), with s scaled by the prewarped frequency 2 fs tan(pi f / fs),
  through scipy.signal.bilinear.

Checks before anything is written: wherever two of these routes apply (butter, iirpeak, iirnotch and the bilinear
prototype), they give the same coefficients to 1e-9; every filter is stable (poles inside the unit circle); the gain at
0 Hz and at half the sample rate is what the analog prototype says at s = 0 and s = infinity; the gain at the frequency
itself is what the prototype says at s = j.

Usage:  gen_filter_reference.py        (needs numpy and scipy; writes src/audio/effects_reference.rs)
The numbers it writes are facts about these filters, generated here, and are released under CC0 1.0.
"""
import os
import numpy as np
from scipy import signal

F32_SQRT_HALF = float(np.float32(1 / np.sqrt(2)))
N = 64
# (kind, frequency Hz, Q, gain dB, sample rate): every value exactly representable as a 32-bit float
CASES = [
    ("LowPass", 1000.0, F32_SQRT_HALF, 0.0, 48000),
    ("LowPass", 100.0, 4.0, 0.0, 44100),
    ("LowPass", 3000.0, F32_SQRT_HALF, 0.0, 8000),
    ("HighPass", 1000.0, F32_SQRT_HALF, 0.0, 48000),
    ("HighPass", 5000.0, 2.0, 0.0, 96000),
    ("BandPass", 1000.0, 1.0, 0.0, 48000),
    ("BandPass", 300.0, 8.0, 0.0, 44100),
    ("Notch", 1000.0, 2.0, 0.0, 48000),
    ("Notch", 7000.0, 0.5, 0.0, 44100),
    ("Peak", 1000.0, 1.0, 12.0, 48000),
    ("Peak", 200.0, 4.0, -18.0, 48000),
    ("Peak", 15000.0, 0.5, 6.0, 44100),
    ("LowShelf", 300.0, F32_SQRT_HALF, 9.0, 48000),
    ("LowShelf", 1500.0, 1.0, -12.0, 44100),
    ("HighShelf", 4000.0, F32_SQRT_HALF, 6.0, 48000),
    ("HighShelf", 8000.0, 0.5, -15.0, 96000),
]
MAG_FREQS = [50.0, 200.0, 1000.0, 3000.0, 10000.0]


def prototype(kind, q, gain_db):
    """The cookbook's analog prototype, as (numerator, denominator) in powers of s, highest first, for f = 1 rad/s."""
    A = 10 ** (gain_db / 40)
    d = [1, 1 / q, 1]
    if kind == "LowPass":
        return [1], d
    if kind == "HighPass":
        return [1, 0, 0], d
    if kind == "BandPass":
        return [1 / q, 0], d
    if kind == "Notch":
        return [1, 0, 1], d
    if kind == "Peak":
        return [1, A / q, 1], [1, 1 / (A * q), 1]
    if kind == "LowShelf":
        return [A, A * np.sqrt(A) / q, A * A], [A, np.sqrt(A) / q, 1]
    if kind == "HighShelf":
        return [A * A, A * np.sqrt(A) / q, A], [1, np.sqrt(A) / q, A]
    raise ValueError(kind)


def bilinear(kind, f, q, gain_db, fs):
    b, a = prototype(kind, q, gain_db)
    w = 2 * fs * np.tan(np.pi * f / fs)  # prewarped, so H(s / w) is exact at f
    scale = lambda p: [c / w ** (len(p) - 1 - i) for i, c in enumerate(p)]
    b2, a2 = signal.bilinear(scale(b), scale(a), fs)
    return b2 / a2[0], a2 / a2[0]


def independent(kind, f, q, fs):
    """scipy's own designs, where scipy has one for this kind."""
    w0 = 2 * np.pi * f / fs
    if kind in ("LowPass", "HighPass") and q == F32_SQRT_HALF:
        return signal.butter(2, f, "low" if kind == "LowPass" else "high", fs=fs)
    if kind in ("BandPass", "Notch"):
        alpha = np.sin(w0) / (2 * q)
        q_scipy = w0 / (2 * np.arctan(alpha))
        return (signal.iirpeak if kind == "BandPass" else signal.iirnotch)(f, q_scipy, fs=fs)
    return None


def proto_gain(kind, q, gain_db, s):
    b, a = prototype(kind, q, gain_db)
    return abs(np.polyval(b, s) / np.polyval(a, s))


def main():
    out = []
    for kind, f, q, gain, fs in CASES:
        bb, ab = bilinear(kind, f, q, gain, fs)
        ind = independent(kind, f, q, fs)
        if ind is not None:
            bi, ai = ind
            bi, ai = np.asarray(bi) / ai[0], np.asarray(ai) / ai[0]
            # q = 1/sqrt(2) rounded to f32 differs from butter's exact value by about 1e-8
            tol = 1e-7 if kind in ("LowPass", "HighPass") else 1e-9
            assert np.allclose(bi, bb, atol=tol, rtol=0), (kind, f, q, bi - bb)
            b, a = bi, ai
            if kind in ("LowPass", "HighPass"):
                b, a = bb, ab  # the f32 Q, exactly as the Rust side uses it (checked against butter just above)
        else:
            b, a = bb, ab
        assert np.all(np.abs(np.roots(a)) < 1), (kind, f, q, "unstable")
        _, h = signal.freqz(b, a, worN=[0.0, f, fs / 2 * 0.999999], fs=fs)
        expect = [proto_gain(kind, q, gain, 0.0), proto_gain(kind, q, gain, 1j)]
        assert np.isclose(abs(h[0]), expect[0], atol=1e-9), (kind, "DC", abs(h[0]), expect[0])
        assert np.isclose(abs(h[1]), expect[1], atol=1e-9), (kind, "at f", abs(h[1]), expect[1])
        big = proto_gain(kind, q, gain, 1j * 1e9)
        assert np.isclose(abs(h[2]), big, atol=1e-3), (kind, "Nyquist", abs(h[2]), big)
        imp = signal.lfilter(b, a, np.r_[1.0, np.zeros(N - 1)])
        step = signal.lfilter(b, a, np.ones(N))
        freqs = [x for x in MAG_FREQS if x < fs / 2] + [f]
        _, hm = signal.freqz(b, a, worN=freqs, fs=fs)
        mags = 20 * np.log10(np.maximum(np.abs(hm), 1e-300))
        out.append((kind, f, q, gain, fs, imp, step, list(zip(freqs, mags))))

    fmt = lambda v: repr(float(v)) if np.isfinite(v) else "f64::NEG_INFINITY"
    lines = [
        "// GENERATED by scripts/gen_filter_reference.py. Do not edit; change the script and run it again.",
        "//",
        "// Reference responses of second-order filters, designed with scipy.signal (butter, iirpeak, iirnotch, or the",
        "// cookbook analog prototype through scipy.signal.bilinear) and run with scipy.signal.lfilter and freqz. The script",
        "// checks that the designs agree where they overlap, that each filter is stable, and its gains at 0 Hz, at its",
        "// frequency and near half the sample rate. These numbers are released under CC0 1.0.",
        "",
        "use super::FilterKind;",
        "",
        "pub(crate) struct Case {",
        "    pub kind: FilterKind,",
        "    pub freq: f32,",
        "    pub q: f32,",
        "    pub gain_db: f32,",
        "    pub rate: u32,",
        "    pub impulse: [f64; 64],",
        "    pub step: [f64; 64],",
        "    /// (frequency in Hz, magnitude in dB)",
        "    pub mags: &'static [(f64, f64)],",
        "}",
        "",
        "pub(crate) static CASES: &[Case] = &[",
    ]
    for kind, f, q, gain, fs, imp, step, mags in out:
        lines.append("    Case {")
        lines.append(f"        kind: FilterKind::{kind},")
        lines.append(f"        freq: {f!r},")
        lines.append(f"        q: {str(np.float32(q))},")  # the shortest form that is exactly this f32
        lines.append(f"        gain_db: {gain!r},")
        lines.append(f"        rate: {fs},")
        for name, arr in (("impulse", imp), ("step", step)):
            lines.append(f"        {name}: [")
            for i in range(0, N, 4):
                lines.append("            " + ", ".join(fmt(v) for v in arr[i:i + 4]) + ",")
            lines.append("        ],")
        lines.append("        mags: &[" + ", ".join(f"({fr!r}, {fmt(m)})" for fr, m in mags) + "],")
        lines.append("    },")
    lines.append("];")
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src", "audio", "effects_reference.rs")
    open(path, "w").write("\n".join(lines) + "\n")
    print(f"wrote {len(out)} cases to {os.path.normpath(path)}")


if __name__ == "__main__":
    main()
