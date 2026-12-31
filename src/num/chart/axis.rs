//! An axis: from numbers to places along it and back, its marks and what stands at them.

use super::Scale;
use crate::num::math::{exp10, log10};

/// The least that the ends of an axis may differ by, next to the size of the numbers.
const NARROW: f64 = 1e-12;
/// The least that they may differ by at all.
const LEAST: f64 = 1e-300;

/// Where numbers lie along an axis: 0 at its low end, 1 at its high end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Along {
    pub lo: f64,
    pub hi: f64,
    pub scale: Scale,
}

impl Along {
    /// Is there room for numbers between these ends?
    pub fn wide_enough(lo: f64, hi: f64, scale: Scale) -> bool {
        lo.is_finite()
            && hi.is_finite()
            && lo < hi
            && match scale {
                Scale::Linear => hi * 0.5 - lo * 0.5 >= (lo.abs().max(hi.abs()) * (NARROW / 2.0)).max(LEAST),
                Scale::Log => lo > 0.0 && log10(hi) - log10(lo) >= 1e-9,
            }
    }

    /// Where `v` lies; NaN for what has no place (on a logarithmic axis, 0 and less).
    pub fn place(&self, v: f64) -> f64 {
        let at = match self.scale {
            Scale::Linear => (v * 0.5 - self.lo * 0.5) / (self.hi * 0.5 - self.lo * 0.5),
            Scale::Log if v > 0.0 => {
                let low = log10(self.lo);
                (log10(v) - low) / (log10(self.hi) - low)
            }
            Scale::Log => f64::NAN,
        };
        if v.is_finite() {
            at.clamp(-1e9, 1e9) // NaN stays NaN
        } else {
            f64::NAN
        }
    }

    /// The number at a place.
    pub fn number(&self, at: f64) -> f64 {
        match self.scale {
            Scale::Linear => self.lo * (1.0 - at) + self.hi * at,
            Scale::Log => {
                let (a, b) = (log10(self.lo), log10(self.hi));
                exp10(a * (1.0 - at) + b * at)
            }
        }
    }
}

/// The ends of an axis that shows the numbers from `lo` to `hi` (either may be missing: `lo > hi`), with some room beside them; `own` is what
/// was asked for, and stays. `zero`: bars stand on the axis, so 0 is on it, with no room past it.
pub(super) fn ends(lo: f64, hi: f64, own: [Option<f64>; 2], scale: Scale, room: f64, zero: bool) -> [f64; 2] {
    let (mut a, mut b) = match scale {
        _ if lo > hi || (scale == Scale::Log && lo <= 0.0) => match scale {
            Scale::Linear => (0.0, 1.0),
            Scale::Log => (1.0, 10.0),
        },
        Scale::Linear => {
            let (mut a, mut b) = if zero { (lo.min(0.0), hi.max(0.0)) } else { (lo, hi) };
            if !Along::wide_enough(a, b, scale) {
                let by = (a.abs().max(b.abs()) * 0.1).max(1e-290);
                let by = if a == 0.0 && b == 0.0 { 1.0 } else { by };
                (a, b) = if zero && a == 0.0 { (0.0, b + by) } else { (a - by, b + by) };
            } else {
                let by = (b * 0.5 - a * 0.5) * (2.0 * room);
                if !(zero && a == 0.0) {
                    a -= by;
                }
                if !(zero && b == 0.0) {
                    b += by;
                }
            }
            (a.max(f64::MIN), b.min(f64::MAX))
        }
        Scale::Log => {
            let (la, lb) = (log10(lo), log10(hi));
            let by = if lb - la < 1e-6 { 0.5 } else { (lb - la) * room };
            let low = if zero {
                // bars need something to stand on: the power of ten under the shortest
                let p = la.floor();
                exp10(if la - p < 1e-9 { p - 1.0 } else { p })
            } else {
                exp10(la - by)
            };
            (low.clamp(5e-324, lo), exp10(lb + by).clamp(hi, f64::MAX))
        }
    };
    a = own[0].unwrap_or(a);
    b = own[1].unwrap_or(b);
    if Along::wide_enough(a, b, scale) {
        return [a, b];
    }
    // One end was asked for, and everything lies on the other side of it: the axis goes on from there.
    let next = |v: f64, up: f64| match scale {
        Scale::Linear => (v + up * v.abs().max(1.0)).clamp(f64::MIN, f64::MAX),
        Scale::Log => (v * if up > 0.0 { 10.0 } else { 0.1 }).clamp(5e-324, f64::MAX),
    };
    match own {
        [Some(a), None] if Along::wide_enough(a, next(a, 1.0), scale) => [a, next(a, 1.0)],
        [None, Some(b)] if Along::wide_enough(next(b, -1.0), b, scale) => [next(b, -1.0), b],
        _ => match scale {
            Scale::Linear => [0.0, 1.0],
            Scale::Log => [1.0, 10.0],
        },
    }
}

/// A mark on an axis.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tick {
    pub at: f64,
    pub label: Label,
}

/// What stands at a mark: some text, and an exponent, raised and smaller.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Label {
    pub text: String,
    pub raised: String,
}

impl Label {
    pub fn plain(text: impl Into<String>) -> Label {
        Label { text: text.into(), raised: String::new() }
    }

    fn len(&self) -> usize {
        self.text.chars().count() + self.raised.chars().count()
    }
}

/// The marks of an axis, at most about `most` (at least 2) of them, and the places of small marks without a number between them.
pub(super) fn ticks(axis: &Along, most: usize) -> (Vec<Tick>, Vec<f64>) {
    let most = most.clamp(2, 50);
    match axis.scale {
        Scale::Linear => (even(axis.lo, axis.hi, most), Vec::new()),
        Scale::Log => powers(axis.lo, axis.hi, most),
    }
}

/// `m` times ten to the `k`, as near as a number can be.
fn decimal(m: i64, k: i32) -> f64 {
    // The parser of the standard library is exact, and does not depend on the system.
    format!("{m}e{k}").parse().unwrap_or(f64::NAN)
}

/// Marks 1, 2 or 5 times a power of ten apart.
fn even(lo: f64, hi: f64, most: usize) -> Vec<Tick> {
    let raw = (hi * 0.5 - lo * 0.5) / most as f64 * 2.0;
    if raw.is_nan() || raw <= 0.0 || raw.is_infinite() {
        return Vec::new();
    }
    let k0 = log10(raw).floor() as i32;
    for (m, k) in (k0 - 1..=k0 + 1).flat_map(|k| [(1, k), (2, k), (5, k)]) {
        let step = decimal(m, k);
        if step < raw * (1.0 - 1e-9) || step <= 0.0 || step.is_infinite() {
            continue;
        }
        let (a, b) = (lo / step, hi / step);
        if a.abs().max(b.abs()) > 1e15 {
            return Vec::new(); // the axis is never as narrow as that
        }
        // a mark at an end counts, also when the division was rounded past it
        let (i0, i1) =
            ((a - 1e-9 * (1.0 + a.abs() * 1e-6)).ceil() as i64, (b + 1e-9 * (1.0 + b.abs() * 1e-6)).floor() as i64);
        let n: Vec<i64> =
            (i0..=i1).map(|i| i * m).filter(|&n| (lo..=hi).contains(&decimal(n, k).clamp(lo, hi))).collect();
        let labels = numbers(&n, k);
        return n.iter().zip(labels).map(|(&n, label)| Tick { at: decimal(n, k).clamp(lo, hi), label }).collect();
    }
    Vec::new()
}

/// How `n` times ten to the `k` are written, all in the same way.
fn numbers(n: &[i64], k: i32) -> Vec<Label> {
    let Some(largest) = n.iter().map(|n| n.unsigned_abs()).max().filter(|&m| m > 0) else {
        return n.iter().map(|_| Label::plain("0")).collect();
    };
    // the power of ten of the largest
    let top = largest.ilog10() as i32 + k;
    // digits after the point that every one of them needs
    let mut spare = 0;
    while spare < 18 && n.iter().all(|n| n % 10i64.pow(spare + 1) == 0) {
        spare += 1;
    }
    let (k_used, scaled): (i32, Vec<i64>) = (k + spare as i32, n.iter().map(|n| n / 10i64.pow(spare)).collect());
    let with = |power: i32| -> Vec<Label> {
        scaled
            .iter()
            .map(|&n| {
                let text = digits(n, k_used - power);
                if power == 0 || n == 0 {
                    return Label::plain(if n == 0 { "0".into() } else { text });
                }
                let raised = signed(i64::from(power));
                match text.as_str() {
                    "1" => Label { text: "10".into(), raised },
                    "\u{2212}1" => Label { text: "\u{2212}10".into(), raised },
                    _ => Label { text: format!("{text}×10"), raised },
                }
            })
            .collect()
    };
    let reach = |l: &[Label]| l.iter().map(Label::len).max().unwrap_or(0);
    if (-5..7).contains(&top) && k_used >= -8 {
        return with(0);
    }
    let short = with(top);
    if (-9..19).contains(&top) && k_used >= -9 {
        let plain = with(0);
        if reach(&plain) <= reach(&short) {
            return plain;
        }
    }
    short
}

/// A whole number with a proper minus sign.
fn signed(n: i64) -> String {
    format!("{}{}", if n < 0 { "\u{2212}" } else { "" }, n.unsigned_abs())
}

/// `n` times ten to the `k` in full, with commas between thousands from 10,000 up.
fn digits(n: i64, k: i32) -> String {
    let mut d = n.unsigned_abs().to_string();
    let mut fraction = String::new();
    if k >= 0 {
        d.push_str(&"0".repeat(k as usize));
    } else {
        let after = k.unsigned_abs() as usize;
        if d.len() <= after {
            d.insert_str(0, &"0".repeat(after + 1 - d.len()));
        }
        fraction = d.split_off(d.len() - after);
    }
    let mut out = String::from(if n < 0 { "\u{2212}" } else { "" });
    let whole = d.len();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && whole > 4 && (whole - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(&fraction);
    }
    out
}

/// The marks of a logarithmic axis: at powers of ten where there are enough of them, else also at 2 and 5 times those, else as on an axis
/// with even steps.
fn powers(lo: f64, hi: f64, most: usize) -> (Vec<Tick>, Vec<f64>) {
    let (a, b) = (log10(lo), log10(hi));
    let (e0, e1) = (a.floor() as i32, b.ceil() as i32);
    let on = |v: f64| v >= lo * (1.0 - 1e-12) && v <= hi * (1.0 + 1e-12) && v > 0.0 && v.is_finite();
    let list = |m: &[i64], every: i32| -> Vec<(i64, i32)> {
        (e0..=e1)
            .filter(|e| e.rem_euclid(every) == 0)
            .flat_map(|e| m.iter().map(move |&m| (m, e)))
            .filter(|&(m, e)| on(decimal(m, e)))
            .collect()
    };
    let every = ((b - a) / most as f64).ceil().max(1.0) as i32;
    let mut at = list(&[1], every);
    if at.len() < 3 && every == 1 {
        let more = list(&[1, 2, 5], 1);
        if more.len() < 3 {
            return (even(lo, hi, most), Vec::new());
        }
        if more.len() <= most {
            at = more;
        } else if at.len() < 2 {
            return (even(lo, hi, most), Vec::new());
        }
    }
    let small = if every == 1 && e1 - e0 <= 16 { list(&[2, 3, 4, 5, 6, 7, 8, 9], 1) } else { Vec::new() };
    let small = small.iter().map(|&(m, e)| decimal(m, e).clamp(lo, hi)).collect();
    let plain = at.iter().all(|&(_, e)| (-4..5).contains(&e));
    let label = |(m, e): (i64, i32)| match (plain, m) {
        (true, _) => Label::plain(digits(m, e)),
        (false, 1) => Label { text: "10".into(), raised: signed(i64::from(e)) },
        (false, _) => Label { text: format!("{m}×10"), raised: signed(i64::from(e)) },
    };
    (at.iter().map(|&(m, e)| Tick { at: decimal(m, e).clamp(lo, hi), label: label((m, e)) }).collect(), small)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lo: f64, hi: f64, scale: Scale, most: usize) -> Vec<String> {
        assert!(Along::wide_enough(lo, hi, scale), "{lo} {hi}");
        let join = |l: Label| if l.raised.is_empty() { l.text } else { format!("{}^{}", l.text, l.raised) };
        ticks(&Along { lo, hi, scale }, most).0.into_iter().map(|t| join(t.label)).collect()
    }

    #[test]
    fn marks_have_round_numbers() {
        use Scale::*;
        assert_eq!(text(0.0, 1.0, Linear, 5), ["0", "0.2", "0.4", "0.6", "0.8", "1.0"]);
        assert_eq!(text(-3.0, 7.0, Linear, 5), ["\u{2212}2", "0", "2", "4", "6"]);
        assert_eq!(text(0.0, 40_000.0, Linear, 4), ["0", "10,000", "20,000", "30,000", "40,000"]);
        assert_eq!(text(1990.0, 2030.0, Linear, 4), ["1990", "2000", "2010", "2020", "2030"]);
        assert_eq!(text(0.0, 3e12, Linear, 3), ["0", "10^12", "2×10^12", "3×10^12"]);
        assert_eq!(
            text(0.0, 2.5e-7, Linear, 5),
            ["0", "0.5×10^\u{2212}7", "1.0×10^\u{2212}7", "1.5×10^\u{2212}7", "2.0×10^\u{2212}7", "2.5×10^\u{2212}7"]
        );
        assert_eq!(text(1e9, 1e9 + 1.0, Linear, 2), ["1,000,000,000.0", "1,000,000,000.5", "1,000,000,001.0"]);
        assert_eq!(text(1.0, 1000.0, Log, 5), ["1", "10", "100", "1000"]);
        assert_eq!(
            text(1e-9, 1e9, Log, 6),
            ["10^\u{2212}9", "10^\u{2212}6", "10^\u{2212}3", "10^0", "10^3", "10^6", "10^9"]
        );
        assert_eq!(text(1.5, 60.0, Log, 6), ["2", "5", "10", "20", "50"]);
        assert_eq!(text(3.0, 4.0, Log, 5), ["3.0", "3.2", "3.4", "3.6", "3.8", "4.0"]);
    }

    /// Random ends of every size: the marks go up, lie on the axis, are neither too many nor (with room for a few) too few, say what they
    /// are, and all in different words.
    #[test]
    fn marks_at_every_size() {
        let mut x = 7u64;
        let mut draw = || {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            x >> 11
        };
        let mut seen = 0;
        for round in 0..60_000u32 {
            let scale = if round.is_multiple_of(2) { Scale::Linear } else { Scale::Log };
            let mut any = || match draw() % 4 {
                0 => f64::from_bits(draw() << 11 | draw() & 2047),
                1 => (draw() % 2001) as f64 - 1000.0,
                2 => [f64::MAX, f64::MIN, 5e-324, 0.0, 1e300, 1e-300, 1.0][(draw() % 7) as usize],
                _ => 1e9 + (draw() % 1000) as f64 * 1e-3,
            };
            let (a, b) = (any(), any());
            let (lo, hi) = (a.min(b), a.max(b));
            if !Along::wide_enough(lo, hi, scale) {
                let [a, b] = if scale == Scale::Log && lo.is_nan() | (lo <= 0.0) {
                    [1.0, 10.0]
                } else if lo.is_finite() && hi.is_finite() {
                    ends(lo, hi, [None; 2], scale, 0.05, round % 3 == 0)
                } else {
                    continue;
                };
                assert!(Along::wide_enough(a, b, scale), "{lo:e} {hi:e} {a:e} {b:e} {scale:?}");
                continue;
            }
            seen += 1;
            let axis = Along { lo, hi, scale };
            assert_eq!((axis.place(lo), axis.place(hi)), (0.0, 1.0));
            let most = 2 + (round % 11) as usize;
            let (t, small) = ticks(&axis, most);
            assert!(t.len() <= most + 2 && (most < 5 || t.len() >= 2), "{lo:e} {hi:e} {scale:?} {most} {t:?}");
            assert!(t.windows(2).all(|w| w[0].at < w[1].at && w[0].label != w[1].label), "{lo:e} {hi:e} {t:?}");
            assert!(t.iter().map(|t| t.at).chain(small).all(|v| (lo..=hi).contains(&v)));
            for t in &t {
                let l = &t.label;
                let s = if l.raised.is_empty() {
                    l.text.clone()
                } else {
                    match l.text.strip_suffix("×10") {
                        Some(m) => format!("{m}e{}", l.raised),
                        None => format!("{}1e{}", if l.text.len() > 2 { "-" } else { "" }, l.raised),
                    }
                };
                let v: f64 = s.replace('\u{2212}', "-").replace(',', "").parse().unwrap();
                // (one a hair past an end stands at the end)
                let hair = if scale == Scale::Linear { (hi * 0.5 - lo * 0.5) * 1e-6 } else { 1e-9 * t.at };
                assert!((v - t.at).abs() <= 1e-14 * t.at.abs() + hair, "{s} {:e}", t.at);
            }
        }
        assert!(seen > 10_000);
    }
}
