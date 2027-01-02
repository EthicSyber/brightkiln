//! Filters from what they are to do: poles and zeros of the analogue models, moved to where they are wanted, and taken over to numbers (by the bilinear transform), in sections of two.

use super::super::element::Complex;
use super::super::math::{asinh, cos_pi, cosh, exp10, sin_pi, sinh, tan};
use super::super::NumError;
use super::filter::Band;
use super::Window;

type C = Complex<f64>;

fn real(x: f64) -> C {
    C::new(x, 0.0)
}

fn over(a: C, b: C) -> C {
    // (b is never 0 or near the ends of what an f64 holds)
    let size = b.re * b.re + b.im * b.im;
    let c = a * b.conj();
    C::new(c.re / size, c.im / size)
}

/// Where the response is without end, where it is 0, and a factor.
struct Model {
    zeros: Vec<C>,
    poles: Vec<C>,
    gain: f64,
}

/// What a model is like: how much it may ripple in the band, or must hold back outside it, in decibels.
pub(super) enum Shape {
    Butterworth,
    Ripple(f64),
    Hold(f64),
}

fn product(all: impl Iterator<Item = C>) -> C {
    all.fold(real(1.0), |p, x| p * x)
}

/// The low pass whose band ends at 1.
fn model(order: usize, shape: &Shape) -> Result<Model, NumError> {
    let n = order as f64;
    // the angles of the poles, as parts of half a turn
    let angles = || (0..order).map(move |i| (2.0 * i as f64 + 1.0 - n) / (2.0 * n));
    let circle = angles().map(|a| C::new(-cos_pi(a), -sin_pi(a)));
    let good = |db: f64| {
        if db > 0.0 && db <= 300.0 {
            Ok(())
        } else {
            Err(NumError::invalid(format!("a filter with {db} decibels")))
        }
    };
    Ok(match *shape {
        Shape::Butterworth => Model { zeros: Vec::new(), poles: circle.collect(), gain: 1.0 },
        Shape::Ripple(db) => {
            good(db)?;
            let e = (exp10(0.1 * db) - 1.0).sqrt();
            let mu = asinh(1.0 / e) / n;
            let poles: Vec<C> = circle.map(|p| C::new(p.re * sinh(mu), p.im * cosh(mu))).collect();
            let gain = product(poles.iter().map(|p| -*p)).re;
            Model {
                zeros: Vec::new(),
                poles,
                gain: if order.is_multiple_of(2) { gain / (1.0 + e * e).sqrt() } else { gain },
            }
        }
        Shape::Hold(db) => {
            good(db)?;
            let mu = asinh((exp10(0.1 * db) - 1.0).sqrt()) / n;
            // (a zero at no end for the middle one of an odd order)
            let zeros: Vec<C> = angles().filter(|a| *a != 0.0).map(|a| C::new(0.0, 1.0 / sin_pi(a))).collect();
            let poles: Vec<C> = circle.map(|p| over(real(1.0), C::new(p.re * sinh(mu), p.im * cosh(mu)))).collect();
            let gain = over(product(poles.iter().map(|p| -*p)), product(zeros.iter().map(|z| -*z))).re;
            Model { zeros, poles, gain }
        }
    })
}

/// Both roots of `x² - 2 b x + c²`.
fn roots(b: C, c: f64) -> [C; 2] {
    let root = (b * b - real(c * c)).sqrt();
    // the larger one first, and the smaller one from the product of both, so that no digits are lost
    let large = if b.re * root.re + b.im * root.im < 0.0 { b - root } else { b + root };
    [large, over(real(c * c), large)]
}

/// The sections of a filter of an order.
pub(super) fn sections(order: usize, shape: Shape, band: Band, rate: f64) -> Result<Vec<[f64; 6]>, NumError> {
    if !(1..=50).contains(&order) {
        return Err(NumError::invalid(format!("a filter of order {order}, where 1 to 50 is possible")));
    }
    let edges = band.edges(rate)?;
    // the edges where the model has to have them, as frequencies are bent on the way over
    let w = edges.map(|f| tan(std::f64::consts::PI * f / rate));
    let Model { zeros, poles, mut gain } = model(order, &shape)?;
    let more = poles.len() - zeros.len();
    let (z, p): (Vec<C>, Vec<C>) = match band {
        Band::Low(_) => {
            gain *= (0..more).fold(1.0, |g, _| g * w[0]);
            (zeros.iter().map(|z| *z * real(w[0])).collect(), poles.iter().map(|p| *p * real(w[0])).collect())
        }
        Band::High(_) => {
            gain *= over(product(zeros.iter().map(|z| -*z)), product(poles.iter().map(|p| -*p))).re;
            let turned = |v: &[C]| v.iter().map(|x| over(real(w[0]), *x)).collect::<Vec<_>>();
            let mut z = turned(&zeros);
            z.extend(vec![real(0.0); more]);
            (z, turned(&poles))
        }
        Band::Pass(..) => {
            let (half, middle) = ((w[1] - w[0]) * 0.5, (w[0] * w[1]).sqrt());
            gain *= (0..more).fold(1.0, |g, _| g * 2.0 * half);
            let apart = |v: &[C]| v.iter().flat_map(|x| roots(*x * real(half), middle)).collect::<Vec<_>>();
            let mut z = apart(&zeros);
            z.extend(vec![real(0.0); more]);
            (z, apart(&poles))
        }
        Band::Stop(..) => {
            let (half, middle) = ((w[1] - w[0]) * 0.5, (w[0] * w[1]).sqrt());
            gain *= over(product(zeros.iter().map(|z| -*z)), product(poles.iter().map(|p| -*p))).re;
            let apart = |v: &[C]| v.iter().flat_map(|x| roots(over(real(half), *x), middle)).collect::<Vec<_>>();
            let mut z = apart(&zeros);
            (0..more).for_each(|_| z.extend([C::new(0.0, middle), C::new(0.0, -middle)]));
            (z, apart(&poles))
        }
    };
    // over to numbers: s becomes (1 + s) / (1 - s), and what was at no end is at -1
    let one = real(1.0);
    gain *= over(product(z.iter().map(|z| one - *z)), product(p.iter().map(|p| one - *p))).re;
    let to = |v: &[C]| v.iter().map(|x| over(one + *x, one - *x)).collect::<Vec<_>>();
    let (mut z, p) = (to(&z), to(&p));
    z.resize(p.len(), real(-1.0));
    let all = pairs(z, p, gain);
    let holds = all.iter().all(|s| s.iter().all(|x| x.is_finite()) && rests(s));
    if !holds || gain == 0.0 {
        return Err(NumError::invalid(format!(
            "a filter of order {order} for {band:?} of {rate} is beyond what numbers can hold"
        )));
    }
    Ok(all)
}

/// One of each pair, above the axis, and those on it. (What is beside the axis by rounding only is on it.)
fn halves(all: Vec<C>) -> Vec<C> {
    let on = |x: &C| x.im.abs() <= 1e-14 * x.re.abs().max(1e-300);
    all.into_iter().filter(|x| x.im > 0.0 || on(x)).map(|x| if on(&x) { real(x.re) } else { x }).collect()
}

/// Poles with the zeros nearest to them, two and two; those nearest to the circle, which ring the most, come last.
fn pairs(z: Vec<C>, p: Vec<C>, gain: f64) -> Vec<[f64; 6]> {
    let (mut z, mut p) = (halves(z), halves(p));
    let far = |x: C| x.re * x.re + x.im * x.im;
    let least = |v: &[C], by: &dyn Fn(C) -> Option<f64>| {
        let all = v.iter().enumerate().filter_map(|(i, x)| by(*x).map(|d| (d, i)));
        all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|m| m.1)
    };
    let is_real = |x: &C| x.im == 0.0;
    let mut all = Vec::new();
    while let Some(i) = least(&p, &|x| Some((1.0 - far(x).sqrt()).abs())) {
        let first = p.remove(i);
        // the polynomial of two that belong together, highest power first
        let of = |a: C, b: Option<C>| match b {
            _ if !is_real(&a) => [1.0, -2.0 * a.re, far(a)],
            Some(b) => [1.0, -(a.re + b.re), a.re * b.re],
            None => [1.0, -a.re, 0.0],
        };
        let mut second = None;
        if is_real(&first) {
            let i = least(&p, &|x| is_real(&x).then(|| (1.0 - far(x).sqrt()).abs()));
            second = i.map(|i| p.remove(i));
        }
        let alone = is_real(&first) && second.is_none();
        // (a pair of zeros has to be left for a pair of poles, where a single zero would leave another one over)
        let singles = z.iter().filter(|x| is_real(x)).count();
        let near = |x: C| far(x - first);
        let i = least(&z, &|x| {
            let fits = if alone { is_real(&x) } else { !is_real(&x) || singles > 1 };
            fits.then(|| near(x))
        });
        let b = match i.map(|i| z.remove(i)) {
            None => [1.0, 0.0, 0.0],
            Some(a) if alone || !is_real(&a) => of(a, None),
            Some(a) => {
                let i = least(&z, &|x| is_real(&x).then(|| near(x)));
                let other = i.map(|i| z.remove(i));
                of(a, other)
            }
        };
        let a = of(first, second);
        all.push([b[0], b[1], b[2], a[0], a[1], a[2]]);
    }
    all.reverse();
    if let Some(s) = all.first_mut() {
        s[..3].iter_mut().for_each(|b| *b *= gain);
    }
    all
}

/// The weights of a filter that only looks back, `firwin` in SciPy.
pub(super) fn taps(many: usize, band: Band, rate: f64, window: Window) -> Result<Vec<f64>, NumError> {
    if !(1..=1 << 24).contains(&many) {
        return Err(NumError::invalid(format!("a filter with {many} weights")));
    }
    let e = band.edges(rate)?.map(|f| 2.0 * f / rate);
    let (bands, at) = match band {
        Band::Low(_) => (vec![[0.0, e[0]]], 0.0),
        Band::High(_) => (vec![[e[0], 1.0]], 1.0),
        Band::Pass(..) => (vec![e], (e[0] + e[1]) * 0.5),
        Band::Stop(..) => (vec![[0.0, e[0]], [e[1], 1.0]], 0.0),
    };
    if many.is_multiple_of(2) && bands.iter().any(|b| b[1] == 1.0) {
        return Err(NumError::invalid(format!(
            "a filter that lets the highest frequencies through needs an odd number of weights, not {many}"
        )));
    }
    let mut w = window.values(many)?;
    let middle = (many - 1) as f64 * 0.5;
    // the sum of the waves of a band up to f
    let waves = |f: f64, m: f64| if m == 0.0 { f } else { sin_pi(f * m) / (std::f64::consts::PI * m) };
    for (i, w) in w.iter_mut().enumerate() {
        let m = i as f64 - middle;
        *w *= bands.iter().map(|b| waves(b[1], m) - waves(b[0], m)).sum::<f64>();
    }
    // exactly 1 in the middle of the band
    let now: f64 = w.iter().enumerate().map(|(i, w)| w * cos_pi((i as f64 - middle) * at)).sum();
    if now.abs() <= 1e-9 {
        return Err(NumError::invalid(format!("{many} weights are too few for {band:?} of {rate}")));
    }
    w.iter_mut().for_each(|w| *w /= now);
    Ok(w)
}

/// Does a section come to rest?
pub(super) fn rests(s: &[f64; 6]) -> bool {
    s[5].abs() < 1.0 && s[4].abs() < 1.0 + s[5]
}
