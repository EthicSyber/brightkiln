//! Checks of `num::signal` on any numbers, for `tests/num_signal.rs` and the fuzz target `num_signal`: nothing panics, and what comes out is what the definitions say.

use brightkiln::num::signal::{
    istft, power_spectrum, smooth, smooth_derivative, spectrogram, stft, Band, Filter, Kalman, Peaks, Pieces, Window,
};
use brightkiln::num::Array;

/// One of the windows; `x` is its number.
pub fn window(which: usize, x: f64) -> Window {
    [
        Window::Rectangle,
        Window::Hann,
        Window::Hamming,
        Window::Blackman,
        Window::BlackmanHarris,
        Window::FlatTop,
        Window::Kaiser(x),
        Window::Gauss(x),
        Window::Tukey(x),
        Window::hiding(x),
    ][which % 10]
}

pub fn windows(w: Window, n: usize) {
    let Ok(all) = w.values(n) else { return };
    assert_eq!(all.len(), n);
    let turned: Vec<f64> = all.iter().rev().copied().collect();
    assert_eq!(all, turned, "{w:?}");
    assert!(all.iter().all(|w| (-0.08..=1.0 + 1e-8).contains(w)), "{w:?} {all:?}");
    if n % 2 == 1 {
        assert!((all[n / 2] - 1.0).abs() < 1e-8, "{w:?} {all:?}");
    }
    assert_eq!(w.periodic(n).unwrap().len(), n);
}

/// A filter that was designed lets nothing become larger, and all through in the middle of its band.
pub fn designed(kind: usize, order: usize, decibels: f64, band: Band, rate: f64, x: &[f64]) {
    let f = match kind % 3 {
        0 => Filter::butterworth(order, band, rate),
        1 => Filter::chebyshev(order, decibels, band, rate),
        _ => Filter::chebyshev_stop(order, decibels, band, rate),
    };
    let Ok(f) = f else { return };
    assert!(f.is_stable(), "{f:?}");
    let poles = order * if matches!(band, Band::Low(_) | Band::High(_)) { 1 } else { 2 };
    assert_eq!(f.sections().unwrap().len(), poles.div_ceil(2));
    used(&f, x);
    // (where the edges are near the ends, or near each other, a coefficient holds too little of them)
    let (Band::Low(a) | Band::High(a) | Band::Pass(a, _) | Band::Stop(a, _)) = band;
    let (Band::Low(b) | Band::High(b) | Band::Pass(_, b) | Band::Stop(_, b)) = band;
    let tame = a / rate > 0.02 && b / rate < 0.48 && (a == b || (b - a) / rate > 0.05);
    if !tame || order > 8 || !(0.1..=80.0).contains(&decibels) {
        return;
    }
    let at: Vec<f64> = (0..=50).map(|i| rate * f64::from(i) / 100.0).collect();
    let all = f.response(&at, rate).unwrap();
    for (at, r) in at.iter().zip(&all) {
        assert!(r.abs() <= 1.0 + 1e-6, "{band:?} of {rate}: {} at {at}", r.abs());
    }
    let full = match band {
        Band::Low(_) | Band::Stop(..) => &all[0],
        Band::High(_) => &all[50],
        Band::Pass(..) => return,
    };
    let least = if kind % 3 == 1 && order.is_multiple_of(2) { 10f64.powf(-decibels / 20.0) } else { 1.0 };
    assert!((full.abs() - least).abs() < 1e-6, "{band:?} of {rate}: {} where {least} is wanted", full.abs());
}

/// All ways to use a filter agree.
pub fn used(f: &Filter, x: &[f64]) {
    let x = Array::from(x.to_vec());
    let y = f.apply(&x).unwrap();
    let mut run = f.run();
    let size = x.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    for (x, y) in x.iter().zip(y.iter()) {
        let now = run.push(x);
        assert!(now.to_bits() == y.to_bits() || (now - y).abs() <= 1e-9 * size || !now.is_finite(), "{now} {y}");
    }
    run.settle(1.0);
    f.response(&[0.0, 0.3, 0.5], 1.0).unwrap();
    assert_eq!(f.apply_both(&x).is_ok(), f.is_stable());
}

/// Pieces of a signal: the power adds up, and the transforms go back.
pub fn pieces(x: &[f64], p: &Pieces) {
    let a = Array::from(x.to_vec());
    let size = x.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if let Ok(s) = spectrogram(&a, 100.0, p) {
        let (rows, columns) = (s.frequencies.len(), s.times.len());
        assert_eq!(s.power.shape(), [rows, columns]);
        assert!(s.power.iter().all(|p| p >= 0.0 || p.is_nan()));
        let mean = power_spectrum(&a, 100.0, p).unwrap();
        assert_eq!((mean.frequencies.len(), mean.power.len()), (rows, rows));
        // Parseval: with no window the power is that of the numbers around their mean
        if p.window == Window::Rectangle && size < 1e100 {
            let n = p.length.min(x.len());
            let piece = &x[..n];
            let middle = piece.iter().sum::<f64>() / n as f64;
            let square = piece.iter().map(|x| (x - middle) * (x - middle)).sum::<f64>() / n as f64;
            let all: f64 = (0..rows).map(|f| s.power.get(&[f, 0]).unwrap()).sum::<f64>() * 100.0 / n as f64;
            assert!((all - square).abs() <= 1e-9 * size * size, "{all} {square}");
        }
    }
    let Ok(s) = stft(&a, p) else { return };
    match istft(&s, p, x.len()) {
        Ok(back) => {
            let good =
                back.iter().zip(x).all(|(a, b)| (a - b).abs() <= 1e-4 * size || !(1e-280..1e150).contains(&size));
            assert!(good, "{x:?} {back:?} {p:?}");
        }
        Err(_) => assert!(p.step * 2 > p.length || !matches!(p.window, Window::Hann | Window::Rectangle)),
    }
}

/// Peaks, beside their definitions.
pub fn peaks(x: &[f64], height: f64, prominence: f64, width: f64, distance: usize) {
    let a = Array::from(x.to_vec());
    let Ok(all) = Peaks::new().find(&a) else {
        assert!(x.iter().any(|x| x.is_nan()));
        return;
    };
    let mut wanted = Vec::new();
    for i in 0..x.len() {
        // from the first number of a flat top
        let end = (i..x.len()).find(|j| x[*j] != x[i]);
        if i > 0 && x[i - 1] < x[i] && end.is_some_and(|e| x[e] < x[i]) {
            wanted.push((i + end.unwrap() - 1) / 2);
        }
    }
    assert_eq!(all.iter().map(|p| p.index).collect::<Vec<_>>(), wanted);
    for p in &all {
        let (left, right) = (x[..p.index].iter().rev(), x[p.index + 1..].iter());
        let low = |side: &mut dyn Iterator<Item = &f64>| {
            side.take_while(|v| **v <= p.height).fold(p.height, |m, v| m.min(*v))
        };
        let base = low(&mut left.into_iter()).max(low(&mut right.into_iter()));
        assert_eq!(p.prominence, p.height - base, "{p:?} of {x:?}");
        assert!(p.width.is_nan() || p.left <= p.index as f64 && p.right >= p.index as f64, "{p:?} of {x:?}");
    }
    let some = Peaks::new().height(height).prominence(prominence).width(width).find(&a).unwrap();
    let wanted: Vec<_> =
        all.iter().filter(|p| p.height >= height && p.prominence >= prominence && p.width >= width).copied().collect();
    assert_eq!(some, wanted);
    let apart = Peaks::new().distance(distance).find(&a).unwrap();
    assert!(apart.windows(2).all(|p| p[1].index - p[0].index >= distance));
    for p in &all {
        let near = |q: &&brightkiln::num::signal::Peak| q.index.abs_diff(p.index) < distance.max(1);
        assert!(apart.iter().filter(near).any(|q| q.height >= p.height), "{p:?} of {x:?}");
    }
}

/// Smoothing leaves a polynomial as it is, and its derivative is that.
pub fn smoothed(x: &[f64], window: usize, degree: usize, derivative: usize, spacing: f64) {
    let a = Array::from(x.to_vec());
    if let Ok(y) = smooth_derivative(&a, window, degree, derivative, spacing) {
        assert_eq!(y.len(), x.len());
        assert!(derivative <= degree || y.iter().all(|y| y == 0.0 || y.is_nan()));
    }
    if window % 2 == 1 && degree < window && degree <= 50 && window <= x.len() {
        let t = |i: usize| 2.0 * i as f64 / x.len() as f64 - 1.0;
        let c: Vec<f64> = (0..=degree).map(|k| f64::from((k * 7 % 5) as u8) - 2.0).collect();
        let line: Vec<f64> = (0..x.len()).map(|i| c.iter().fold(0.0, |s, c| s * t(i) + c)).collect();
        let y = smooth(&Array::from(line.clone()), window, degree).unwrap();
        let good = y.iter().zip(&line).all(|(a, b)| (a - b).abs() < 1e-11 * (degree + 1) as f64);
        assert!(good, "{window} {degree} {line:?} {y:?}");
    }
}

/// Following anything: covariances stay covariances.
pub fn followed(x: &[f64], time: f64, drift: f64, noise: f64) {
    let Ok(k) = Kalman::motion(1, time, drift, noise) else { return };
    let x = Array::from(x.to_vec());
    for t in [k.follow(&x), k.smooth(&x)].into_iter().flatten() {
        assert_eq!((t.states.shape(), t.spreads.shape()), (&[x.len(), 2][..], &[x.len(), 2, 2][..]));
        let most = t.spreads.iter().fold(0.0f64, |m, s| m.max(s.abs()));
        let on = |i: usize, k: usize| t.spreads.get(&[i, k, k]).unwrap();
        assert!((0..x.len()).all(|i| on(i, 0) >= -1e-9 * most && on(i, 1) >= -1e-9 * most), "{:?}", t.spreads.to_vec());
    }
}
