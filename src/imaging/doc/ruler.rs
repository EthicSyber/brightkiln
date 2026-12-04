//! Rulers (0.34 5a1): where a view's rulers put their marks and numbers. The view gives the marks; the app draws
//! them beside the view (it has the text), and drags new guides out of them with
//! [`Tools::guide_from_ruler`](super::tools::Tools::guide_from_ruler).

use super::{Document, View};
use crate::imaging::meta::DensityUnit;

/// What a ruler counts in. Lengths use the document's density ([`ImageMeta::density`](crate::imaging::ImageMeta)),
/// or 72 pixels per inch when it has none (or only an aspect ratio).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RulerUnits {
    /// Canvas pixels (marks on whole pixels only).
    #[default]
    Pixels,
    /// Inches.
    Inches,
    /// Centimetres.
    Centimeters,
    /// Millimetres.
    Millimeters,
}

/// Every unit, in the order [`RulerUnits::name`] lists them.
const UNITS: [(RulerUnits, &str); 4] = [
    (RulerUnits::Pixels, "pixels"),
    (RulerUnits::Inches, "inches"),
    (RulerUnits::Centimeters, "centimeters"),
    (RulerUnits::Millimeters, "millimeters"),
];

impl RulerUnits {
    /// Every unit.
    pub const ALL: [RulerUnits; 4] =
        [RulerUnits::Pixels, RulerUnits::Inches, RulerUnits::Centimeters, RulerUnits::Millimeters];

    /// The unit's name in text: `pixels`, `inches`, `centimeters`, `millimeters`.
    pub fn name(self) -> &'static str {
        UNITS.iter().find(|u| u.0 == self).map_or("pixels", |u| u.1)
    }

    /// The unit of a name ([`RulerUnits::name`]).
    pub fn from_name(name: &str) -> Option<RulerUnits> {
        UNITS.iter().find(|u| u.1 == name).map(|u| u.0)
    }

    /// Canvas pixels per unit at `ppi` pixels per inch.
    pub(crate) fn pixels_per(self, ppi: f64) -> f64 {
        match self {
            RulerUnits::Pixels => 1.0,
            RulerUnits::Inches => ppi,
            RulerUnits::Centimeters => ppi / 2.54,
            RulerUnits::Millimeters => ppi / 25.4,
        }
    }
}

/// One mark of a ruler ([`View::ruler_marks`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RulerMark {
    /// Where it falls along the ruler, in logical pixels from the view's left edge (horizontal ruler) or top edge
    /// (vertical ruler).
    pub at: f64,
    /// The length it stands for, in the ruler's units from the canvas's origin.
    pub value: f64,
    /// Whether it is a major mark (one with a number).
    pub major: bool,
    /// The number written at a major mark (`value` with as many decimals as the marks' step needs; none for a
    /// minor mark).
    pub label: Option<String>,
}

/// Major marks are at least this far apart, in logical pixels.
pub const RULER_MAJOR_GAP: f64 = 64.0;

/// Minor marks are at least this far apart, in logical pixels (none when even halves would be closer).
pub const RULER_MINOR_GAP: f64 = 6.0;

/// 10 to the power `k` (`k` from 0 to 15), exactly.
fn ten(k: u32) -> f64 {
    10u64.pow(k) as f64
}

/// `m · 10^k` (`m` 1, 2 or 5), as exactly as a float holds it: a product for `k ≥ 0`, one correctly rounded
/// division below, so every machine gives the same step.
fn step_of(m: u32, k: i32) -> f64 {
    if k >= 0 {
        m as f64 * ten(k as u32)
    } else {
        m as f64 / ten((-k) as u32)
    }
}

/// The major step (`m`, `k`) whose length on the screen (`m · 10^k · s` logical pixels) first reaches the gap,
/// from 10⁻⁶ up (from 1 for pixels).
fn major_step(s: f64, pixels: bool) -> Option<(u32, i32)> {
    let k0 = if pixels { 0 } else { -6 };
    for k in k0..=12 {
        for m in [1, 2, 5] {
            if step_of(m, k) * s >= RULER_MAJOR_GAP {
                return Some((m, k));
            }
        }
    }
    None
}

/// The minor marks per major step: the most of those its mantissa divides into (10, 5, 4, 2) whose gap stays at
/// least [`RULER_MINOR_GAP`]; pixels keep whole pixels.
fn minors(m: u32, k: i32, s: f64, pixels: bool) -> u32 {
    let parts: &[u32] = match m {
        1 => &[10, 5, 2],
        2 => &[4, 2],
        _ => &[5],
    };
    for &n in parts {
        let whole = !pixels || (k >= 0 && (m as u64 * 10u64.pow(k as u32)).is_multiple_of(n as u64));
        if whole && step_of(m, k) / n as f64 * s >= RULER_MINOR_GAP {
            return n;
        }
    }
    1
}

impl View {
    /// The marks of the ruler along the view's top edge (`vertical` false: it measures canvas x) or left edge
    /// (`vertical` true: canvas y), in `units`, from the canvas's origin, for the view as it is now (its zoom,
    /// origin and flip; a turned view's rulers have no marks, as its canvas axes do not run along its edges).
    ///
    /// Major marks fall on multiples of the smallest step of 1, 2 or 5 times a power of ten that puts them
    /// [`RULER_MAJOR_GAP`] logical pixels apart or more (whole pixels for [`RulerUnits::Pixels`]), each with its
    /// number; minor marks divide each step into 10, 5, 4 or 2 parts while they stay [`RULER_MINOR_GAP`] apart.
    /// The marks cover the view's length (the first at or before its start, the last at or after its end), in
    /// order of `value`. Lengths other than pixels use the document's density along that axis, or 72 pixels per
    /// inch without one.
    pub fn ruler_marks(&self, doc: &Document, vertical: bool, units: RulerUnits) -> Vec<RulerMark> {
        if self.rotation() != 0.0 {
            return Vec::new();
        }
        let ppi = doc
            .meta()
            .density
            .and_then(|d| {
                let v = if vertical { d.y } else { d.x } as f64;
                match d.unit {
                    DensityUnit::Inch if v > 0.0 => Some(v),
                    DensityUnit::Meter if v > 0.0 => Some(v * 0.0254),
                    _ => None,
                }
            })
            .unwrap_or(72.0);
        let per = units.pixels_per(ppi);
        let s = self.zoom() * per;
        let pixels = units == RulerUnits::Pixels;
        let Some((m, k)) = major_step(s, pixels) else { return Vec::new() };
        let n = minors(m, k, s, pixels);
        let (w, h) = self.size();
        let len = if vertical { h } else { w } as f64 / self.scale();
        let along = |p: (f64, f64)| if vertical { p.1 } else { p.0 };
        let a = along(self.to_canvas(0.0, 0.0)) / per;
        let b = along(self.to_canvas(if vertical { 0.0 } else { len }, if vertical { len } else { 0.0 })) / per;
        let (lo, hi) = (a.min(b), a.max(b));
        // marks are counted in minor steps of m·10^k / n, as whole numbers: value = i·m·10^k / n
        let minor = step_of(m, k) / n as f64;
        let (i0, i1) = ((lo / minor).floor(), (hi / minor).ceil());
        if !(i0.is_finite() && i1.is_finite()) || i1 - i0 > 100_000.0 {
            return Vec::new();
        }
        let decimals = (-k).max(0) as usize;
        let mut out = Vec::with_capacity((i1 - i0) as usize + 1);
        let mut i = i0 as i64;
        while i as f64 <= i1 {
            let major = i.rem_euclid(n as i64) == 0;
            // whole multiples of the step for majors, so their numbers come out exact
            let value = if major {
                let j = (i / n as i64) as f64;
                if k >= 0 {
                    j * step_of(m, k)
                } else {
                    j * m as f64 / ten((-k) as u32)
                }
            } else if k >= 0 {
                i as f64 * (m as f64 * ten(k as u32)) / n as f64
            } else {
                i as f64 * m as f64 / (n as f64 * ten((-k) as u32))
            } + 0.0;
            let c = value * per;
            let at = along(if vertical { self.to_screen(0.0, c) } else { self.to_screen(c, 0.0) });
            let label = major.then(|| format!("{value:.decimals$}"));
            out.push(RulerMark { at, value, major, label });
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::meta::Density;
    use crate::imaging::Depth;

    #[test]
    fn steps_and_labels() {
        let doc = Document::new(1000, 800, Depth::U8).unwrap();
        let mut v = View::new(400, 300, 1.0).unwrap();
        v.update(&doc);
        v.set_zoom(1.0, None).unwrap();
        v.set_origin(0, 0);
        let m = v.ruler_marks(&doc, false, RulerUnits::Pixels);
        // 100% : majors every 100 pixels (64 needs 100), minors every 10
        let majors: Vec<_> = m.iter().filter(|k| k.major).map(|k| k.label.clone().unwrap()).collect();
        assert_eq!(majors, ["0", "100", "200", "300", "400"]);
        assert_eq!(m.iter().filter(|k| !k.major).count(), 36);
        assert!(m.iter().all(|k| k.at == k.value));
        // inches at 72 ppi: 1 inch is 72 logical pixels, a major each inch, tenths between
        let i = v.ruler_marks(&doc, true, RulerUnits::Inches);
        assert_eq!(i[0].label.as_deref(), Some("0"));
        assert_eq!(i[10].label.as_deref(), Some("1"));
        assert_eq!(i[10].at, 72.0);
        let mut d2 = doc.clone();
        let mut meta = d2.meta().clone();
        meta.density = Some(Density { x: 300, y: 300, unit: DensityUnit::Inch });
        d2.set_meta(meta);
        let mm = v.ruler_marks(&d2, false, RulerUnits::Millimeters);
        // 300 ppi: a mm is 11.81 logical pixels; majors every 10 mm
        assert_eq!(mm.iter().find(|k| k.major && k.value > 0.0).unwrap().label.as_deref(), Some("10"));
        v.set_rotation(10.0).unwrap();
        assert!(v.ruler_marks(&doc, false, RulerUnits::Pixels).is_empty());
    }

    #[test]
    fn small_steps_have_decimals() {
        let doc = Document::new(2000, 2000, Depth::U8).unwrap();
        let mut v = View::new(400, 300, 1.0).unwrap();
        v.update(&doc);
        v.set_zoom(4.0, None).unwrap();
        v.set_origin(0, 0);
        // at 400%, an inch at 72 ppi is 288 logical pixels: majors every half inch
        let m = v.ruler_marks(&doc, false, RulerUnits::Inches);
        let labels: Vec<_> = m.iter().filter_map(|k| k.label.clone()).collect();
        assert_eq!(&labels[..3], ["0.0", "0.5", "1.0"]);
        // pixels never go below one
        v.set_zoom(32.0, None).unwrap();
        let p = v.ruler_marks(&doc, false, RulerUnits::Pixels);
        assert!(p.iter().all(|k| k.value.fract() == 0.0));
        let majors: Vec<f64> = p.iter().filter(|k| k.major).map(|k| k.value).collect();
        assert_eq!(majors[1] - majors[0], 2.0);
        assert_eq!(p[1].value - p[0].value, 1.0);
    }
}
