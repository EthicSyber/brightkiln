"""Numbers taken at regular times (`num.signal`). The numbers beside which it is put are SciPy's where nothing else is said."""
import copy
import gc
import math

import pytest

from brightkiln import num

s = num.signal
X = [0.5, 2.0, -1.0, 3.25, 0.0, -2.5, 4.0, 1.0, 1.5, -0.75, 2.25, 3.0, -4.0, 0.125, 1.0, 2.0]


def wave(f, rate=100, n=400):
    return num.sin(num.arange(n) * (2 * math.pi * f / rate))


def test_windows():
    assert s.window("hann", 5).tolist() == [0, 0.5, 1, 0.5, 0] and s.window("hann", 4, periodic=True).tolist() == [0, 0.5, 1, 0.5]
    assert s.window(("kaiser", 0), 3).tolist() == [1, 1, 1] == s.window("rectangle", 3).tolist()
    assert all(s.window(w if w not in s._WITH_NUMBER else (w, 0.5), 9).shape == (9,) for w in s.WINDOWS)
    for wrong in ("hat", ("hann", 3), "kaiser", ("tukey", 2)):
        with pytest.raises(ValueError):
            s.window(wrong, 5)


def test_filters():
    F = s.Filter
    both = wave(3) + wave(40)
    for f in (F.butterworth(4, below=10, rate=100), F.chebyshev(4, 0.1, below=10, rate=100), F.chebyshev_stop(5, 60, below=20, rate=100),
              F.weights(101, below=10, rate=100), F.weights(51, below=12, rate=100, window=("hiding", 60))):
        assert f.is_stable and (f.sections is None) != (f.coefficients is None)
        assert abs(f.apply_both(both) - wave(3))[50:350].max() < 0.02
        assert abs(f.response([0, 40], 100)).tolist() == [pytest.approx(1, abs=0.02), pytest.approx(0, abs=0.01)]
    assert abs(F.butterworth(3, between=(10, 20), rate=100).response([10, 20], 100)).tolist() == pytest.approx([0.5**0.5] * 2)
    assert abs(F.butterworth(3, without=(30, 45), rate=100).apply_both(both) - wave(3))[50:350].max() < 0.02
    assert abs(F.butterworth(3, above=20, rate=100).apply_both(both) - wave(40))[50:350].max() < 0.02
    assert abs(F.notch(40, rate=100).apply(both) - wave(3))[300:].max() < 0.05
    # SciPy's butter(2, 20, fs=100) has the same coefficients
    assert F.butterworth(2, below=20, rate=100).sections.tolist()[0] == pytest.approx([0.20657208, 0.41314417, 0.20657208, 1, -0.36952738, 0.19581571])
    # a table holds a signal in each row
    f = F.butterworth(2, below=10, rate=100)
    assert f.apply([X, X[::-1]]).tolist() == [f.apply(X).tolist(), f.apply(X[::-1]).tolist()]
    again = F.from_sections(f.sections)
    assert again.apply(X).tolist() == f.apply(X).tolist()


def test_wrong_filters():
    F = s.Filter
    for wrong in (dict(), dict(below=1, above=2)):
        with pytest.raises(TypeError, match="below"):
            F.butterworth(2, rate=10, **wrong)
    for wrong in (lambda: F.butterworth(2, below=5, rate=10), lambda: F.butterworth(-1, below=1, rate=10), lambda: F.butterworth(0, below=1, rate=10), lambda: F.butterworth(2, between=(3, 2), rate=10),
                  lambda: F.ratio([1], [0]), lambda: F.from_sections([1, 2]), lambda: F.weights(10, above=1, rate=10)):
        with pytest.raises(ValueError):
            wrong()
    with pytest.raises(TypeError):
        F()


def test_a_filter_at_work():
    f = s.Filter.ratio([0.2, 0.3], [1, -0.5])
    r = f.run()
    out = [r.push(v) for v in X[:5]]
    assert out + r.push(X[5:]).tolist() == f.apply(X).tolist()
    r.clear()
    assert r.push(X[0]) == out[0]
    assert f.run(settled=3).push(3) == pytest.approx(3) and r.push([]).shape == (0,)
    with pytest.raises(ValueError):
        r.settle(math.nan)
    with pytest.raises(TypeError):
        s.RunningFilter()


def test_spectra():
    x = 2 * wave(10, n=1000) + 0.5 * wave(30, n=1000)
    f, p = s.power_spectrum(x, 100, 200)
    assert f[p.argmax()] == 10 and p.sum() * 0.5 == pytest.approx(2 + 0.125)
    g = s.spectrogram(x, 100, 200, step=50)
    assert g.power.shape == (101, 17) and g.times[:2].tolist() == [1, 1.5] and g.frequencies.shape == (101,)
    for how in (dict(), dict(step=25, window="blackman"), dict(window=("gauss", 20))):
        t = s.stft(x, 100, **how)
        assert abs(s.istft(t, 1000, 100, **how) - x).max() < 1e-12
    for wrong in (lambda: s.stft(x, 0), lambda: s.stft(x, 10, step=0), lambda: s.istft(s.stft(x, 10, step=10), 1000, 10, step=10), lambda: s.spectrogram([X], 1)):
        with pytest.raises(ValueError):
            wrong()


def test_peaks():
    p = s.peaks(X)
    assert p.index.tolist() == [1, 3, 6, 8, 11] and p.prominence.tolist() == [1.5, 4.25, 6.5, 0.5, 3.75]
    assert p.height.tolist() == [X[i] for i in p.index.tolist()] and (p.right - p.left).tolist() == pytest.approx(p.width.tolist())
    assert s.peaks(X, height=3).index.tolist() == [3, 6, 11] and s.peaks(X, prominence=4, width=1).index.tolist() == [i for i, d, w in zip(p.index.tolist(), p.prominence.tolist(), p.width.tolist()) if d >= 4 and w >= 1]
    assert s.peaks(X, distance=4).index.tolist() == [1, 6, 11] and s.peaks([]).index.tolist() == []
    for wrong in (lambda: s.peaks(X, height=math.nan), lambda: s.peaks([1, math.nan, 0]), lambda: s.peaks(X, distance=-1), lambda: s.peaks([X])):
        with pytest.raises(ValueError):
            wrong()


def test_smoothing():
    t = num.arange(30) * 0.5
    cubic = t * t * t - 3 * t
    assert abs(s.smooth(cubic, 7, 3) - cubic).max() < 1e-10
    assert abs(s.smooth(cubic, 7, 3, derivative=1, spacing=0.5) - (3 * t * t - 3)).max() < 1e-9
    assert s.smooth(X, 5).tolist()[2] == pytest.approx((-3 * X[0] + 12 * X[1] + 17 * X[2] + 12 * X[3] - 3 * X[4]) / 35)
    with pytest.raises(ValueError):
        s.smooth(X, 4)


def test_following():
    seen = [0.1, 2.3, 3.8, 6.2, math.nan, 9.9]
    k = s.Kalman.motion(1, 1.0, 0.1, 0.5)
    track, back = k.follow(seen), k.smooth(num.array(seen).reshape(-1, 1))
    assert track.states.shape == (6, 2) and track.spreads.shape == (6, 2, 2) and track.likelihood == back.likelihood
    assert back.states[4].round().tolist() == [8, 2] and track.states[5].tolist() == back.states[5].tolist()
    assert back.spreads[0, 0, 0] < track.spreads[0, 0, 0]
    # step by step it is the same
    for i, v in enumerate(seen):
        if i:
            k.predict()
        k.update(v)
        if i == 2:
            other, third = k.copy(), copy.deepcopy(k)
    assert k.state.tolist() == track.states[5].tolist() and k.spread.tolist() == track.spreads[5].tolist() and k.likelihood == track.likelihood
    assert other.state.tolist() == track.states[2].tolist() == third.state.tolist()
    k.start([0, 1], num.eye(2))
    assert k.state.tolist() == [0, 1] and k.spread.tolist() == [[1, 0], [0, 1]]
    # a level that does not change is the mean
    mean = s.Kalman([[1.0]], [[1.0]], [[0.0]], [[4.0]])
    mean.start([0], [[1e12]])
    assert mean.follow(X).states[-1, 0] == pytest.approx(sum(X) / 16)
    for wrong in (lambda: k.update([1, 2]), lambda: k.start([1], num.eye(2)), lambda: s.Kalman([[1.0]], [[1.0]], [[0.0]], [[-1.0]]), lambda: s.Kalman.motion(0, 1, 1, 1), lambda: k.follow([[1, 2, 3]])):
        with pytest.raises(ValueError):
            wrong()


def test_nothing_is_left():
    gc.collect()
    before = s.live_handles()
    f = s.Filter.notch(10, rate=100)
    r, k = f.run(), s.Kalman.motion(2, 1, 1, 1)
    assert s.live_handles() == before + 3
    del f, r, k
    gc.collect()
    assert s.live_handles() == before
