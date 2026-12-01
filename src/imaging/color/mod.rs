//! Colour management: ICC profiles read and written, and transforms between them (0.34 4a).
//!
//! **Profiles.** [`Profile::parse`] reads ICC version 2 and 4 profiles of the two kinds screens, cameras and image
//! files use most: RGB matrix/TRC profiles (three colorants and three tone curves) and grey TRC profiles (one tone
//! curve). Tone curves may be sampled (`curv`) or parametric (`para`, all five functions). Other profiles (lookup
//! tables, CMYK, Lab, device links, named colours, ICC version 5) are recognised by their header and refused with
//! [`ErrorKind::Format`](super::ErrorKind::Format); [`ProfileInfo::read`] describes any profile without refusing
//! it, so a caller can keep it as it is. Every offset and size in a profile is checked against its bytes, so any
//! input is safe to give.
//!
//! sRGB, linear sRGB and Display P3 are built in ([`Profile::srgb`], [`Profile::linear_srgb`],
//! [`Profile::display_p3`]); [`Profile::rgb`] and [`Profile::grey`] build others from chromaticities and a curve,
//! adapted to the D50 white of the profile connection space with the Bradford transform. A built profile is written
//! as an ICC version 4 profile and read back, so [`Profile::icc`] can be embedded and reads back equal.
//! [`Profile::from_meta`] finds an image's profile from its metadata: the ICC profile, else the sRGB chunk, else the
//! gamma and chromaticities.
//!
//! **Transforms.** A [`Transform`] maps colours from one profile to another by the relative colorimetric intent
//! (matrix/TRC profiles have no other): each sample is decoded by its source curve, the three linear values go
//! through the source's colorant matrix to D50 XYZ and back through the destination's, and the result is encoded by
//! the destination's curve. Colours outside the destination clip. The exact arithmetic is in [`Transform`]'s
//! documentation: the fast path gives exactly what that rule gives, every code. Alpha is kept; a raster keeps its
//! depth and colour-space tag. Nothing in brightkiln applies a profile unless asked: decoding, encoding and every
//! operation keep working on the stored values as before.
//!
//! ```
//! use brightkiln::imaging::color::{Profile, Transform};
//! use brightkiln::imaging::{PixelFormat, Raster, Runner};
//!
//! let mut img = Raster::new(1, 1, PixelFormat::RGB8).unwrap();
//! img.fill([1.0, 0.0, 0.0, 1.0]); // sRGB's pure red
//! let t = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap();
//! let p3 = t.apply(&img, &Runner::default()).unwrap();
//! assert_eq!(p3.to_bytes(), vec![234, 51, 35]); // inside Display P3's larger gamut
//! ```

mod icc;
pub(crate) mod lin;
mod xform;

pub use xform::Transform;

use super::{Chromaticities, IccProfile, ImageMeta, ImagingError};
use std::fmt;
use std::sync::{Arc, OnceLock};

/// A tone curve: how a stored value (0 to 1) maps to linear light (0 to 1).
///
/// [`Curve::eval`] gives the rule for each kind. Inputs are clamped to 0..=1 first and results to 0..=1 after
/// (NaN becomes 0), so any curve read from a file is safe to evaluate.
///
/// ```
/// use brightkiln::imaging::color::Curve;
/// assert_eq!(Curve::Gamma(2.0).eval(0.5), 0.25);
/// assert_eq!(Curve::Identity.eval(1.5), 1.0);
/// assert!((Curve::srgb().eval(0.5) - 0.2140).abs() < 1e-4);
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    /// y = x (an ICC `curv` with no entries).
    Identity,
    /// y = x^g (an ICC `curv` with one entry, or a `para` of function 0).
    Gamma(f64),
    /// Samples spread evenly over 0..=1, each 0..=65535, interpolated linearly (an ICC `curv` with two or more
    /// entries).
    Sampled(Arc<[u16]>),
    /// An ICC parametric curve (`para`): `kind` 0 to 4 and its parameters in the ICC order `g, a, b, c, d, e, f`
    /// (unused ones 0). Kind 0 reads as [`Curve::Gamma`].
    Parametric {
        /// The function, 1 to 4 (0 reads as [`Curve::Gamma`]).
        kind: u8,
        /// `g, a, b, c, d, e, f`.
        params: [f64; 7],
    },
}

impl Curve {
    /// sRGB's curve as a parametric function 3 (`g` 2.4, `a` 1/1.055, `b` 0.055/1.055, `c` 1/12.92, `d` 0.04045),
    /// each parameter rounded to the ICC's 16.16 fixed point as a written profile holds it.
    pub fn srgb() -> Curve {
        let p = [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045, 0.0, 0.0];
        Curve::Parametric { kind: 3, params: p.map(icc::fixed) }
    }

    /// The linear value of `x`. With `x` clamped to 0..=1 (NaN as 0), and `p(t)` = `t^g` for `t > 0`, else 0:
    ///
    /// - `Identity`: `x`; `Gamma(g)`: `x^g` (`powf`).
    /// - `Sampled(s)` with `n` samples: `i = min(floor(x (n - 1)), n - 2)`, `f = x (n - 1) - i`, and
    ///   `(s[i] + (s[i + 1] - s[i]) f) / 65535` (one sample: `s[0] / 65535`).
    /// - `Parametric` 1: `p(a x + b)`; 2: `p(a x + b) + c`; 3: `p(a x + b)` when `x >= d`, else `c x`;
    ///   4: `p(a x + b) + e` when `x >= d`, else `c x + f`.
    ///
    /// The result is clamped to 0..=1, NaN giving 0.
    pub fn eval(&self, x: f64) -> f64 {
        let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
        let y = match self {
            Curve::Identity => x,
            Curve::Gamma(g) => x.powf(*g),
            Curve::Sampled(s) => match s.len() {
                0 => x,
                1 => s[0] as f64 / 65535.0,
                n => {
                    let pos = x * (n - 1) as f64;
                    let i = (pos.floor() as usize).min(n - 2);
                    let f = pos - i as f64;
                    let (a, b) = (s[i] as f64, s[i + 1] as f64);
                    (a + (b - a) * f) / 65535.0
                }
            },
            Curve::Parametric { kind, params } => {
                let [g, a, b, c, d, e, f] = *params;
                let p = |t: f64| if t > 0.0 { t.powf(g) } else { 0.0 };
                match kind {
                    0 => p(x),
                    1 => p(a * x + b),
                    2 => p(a * x + b) + c,
                    3 => {
                        if x >= d {
                            p(a * x + b)
                        } else {
                            c * x
                        }
                    }
                    _ => {
                        if x >= d {
                            p(a * x + b) + e
                        } else {
                            c * x + f
                        }
                    }
                }
            }
        };
        if y.is_nan() {
            0.0
        } else {
            y.clamp(0.0, 1.0)
        }
    }
}

/// CIE x, y chromaticities of a white point and three primaries, for [`Profile::rgb`].
///
/// ```
/// use brightkiln::imaging::color::Primaries;
/// assert_eq!(Primaries::SRGB.white, [0.3127, 0.3290]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primaries {
    /// The white point's x, y.
    pub white: [f64; 2],
    /// Red's x, y.
    pub red: [f64; 2],
    /// Green's x, y.
    pub green: [f64; 2],
    /// Blue's x, y.
    pub blue: [f64; 2],
}

// Rust-only presets (cbindgen: ignore)
/// cbindgen:ignore
impl Primaries {
    /// sRGB's (ITU-R BT.709 primaries, D65 white).
    pub const SRGB: Primaries = primaries_srgb();
    /// Display P3's (DCI-P3 primaries, D65 white).
    pub const DISPLAY_P3: Primaries = primaries_p3();

    /// The chromaticities a PNG `cHRM` chunk (or [`ImageMeta::chromaticities`]) holds.
    pub fn from_chromaticities(c: &Chromaticities) -> Primaries {
        let f = |v: [u32; 2]| [v[0] as f64 / 100_000.0, v[1] as f64 / 100_000.0];
        Primaries { white: f(c.white), red: f(c.red), green: f(c.green), blue: f(c.blue) }
    }
}

const fn primaries_srgb() -> Primaries {
    Primaries { white: [0.3127, 0.3290], red: [0.64, 0.33], green: [0.30, 0.60], blue: [0.15, 0.06] }
}

const fn primaries_p3() -> Primaries {
    Primaries { white: [0.3127, 0.3290], red: [0.680, 0.320], green: [0.265, 0.690], blue: [0.150, 0.060] }
}

/// What a profile maps colours with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Colors {
    /// Linear RGB to D50 XYZ (rows X, Y, Z; columns the red, green and blue colorants) and the three curves.
    Rgb { m: [[f64; 3]; 3], curves: [Curve; 3] },
    /// The grey curve (linear grey is Y, D50 white times it).
    Grey { curve: Curve },
}

struct Inner {
    icc: Vec<u8>,
    name: String,
    version: (u8, u8),
    colors: Colors,
    fingerprint: u64,
}

/// An ICC colour profile brightkiln can apply: RGB matrix/TRC or grey TRC (see the [module](self)).
///
/// Cloning shares it. Two profiles compare equal when they map colours the same way (the same colorants and
/// curves), whatever their names and other tags; [`Profile::fingerprint`] tells their bytes apart.
///
/// ```
/// use brightkiln::imaging::color::Profile;
/// let srgb = Profile::srgb();
/// assert_eq!(Profile::parse(srgb.icc()).unwrap(), srgb);
/// assert_eq!(srgb.name(), "sRGB");
/// assert!(!srgb.is_grey());
/// assert_ne!(srgb, Profile::display_p3());
/// ```
#[derive(Clone)]
pub struct Profile {
    inner: Arc<Inner>,
}

impl PartialEq for Profile {
    fn eq(&self, o: &Profile) -> bool {
        Arc::ptr_eq(&self.inner, &o.inner) || self.inner.colors == o.inner.colors
    }
}

impl fmt::Debug for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Profile")
            .field("name", &self.inner.name)
            .field("version", &self.inner.version)
            .field("grey", &self.is_grey())
            .field("bytes", &self.inner.icc.len())
            .finish()
    }
}

/// The D50 white of the profile connection space, as an ICC profile holds it (16.16 fixed point).
pub(crate) const D50: [f64; 3] = [63190.0 / 65536.0, 1.0, 54061.0 / 65536.0];

impl Profile {
    /// Reads an ICC profile (see the [module](self) for the kinds read). Errors: a profile cut short or malformed
    /// ([`ErrorKind::Format`](super::ErrorKind::Format)), one of a kind not supported (the same kind, saying
    /// which), and a colorant matrix that cannot be inverted.
    pub fn parse(bytes: &[u8]) -> Result<Profile, ImagingError> {
        let p = icc::parse(bytes)?;
        Ok(Profile::make(bytes[..p.size].to_vec(), p.name, p.version, p.colors))
    }

    fn make(icc: Vec<u8>, name: String, version: (u8, u8), colors: Colors) -> Profile {
        let fingerprint = fnv(&icc);
        Profile { inner: Arc::new(Inner { icc, name, version, colors, fingerprint }) }
    }

    /// sRGB (IEC 61966-2-1): BT.709 primaries, D65 white adapted to D50, the sRGB curve ([`Curve::srgb`]).
    pub fn srgb() -> Profile {
        static P: OnceLock<Profile> = OnceLock::new();
        P.get_or_init(|| Profile::rgb(&Primaries::SRGB, Curve::srgb(), "sRGB").expect("sRGB builds")).clone()
    }

    /// Linear sRGB: sRGB's primaries with no curve (the stored values are linear light).
    pub fn linear_srgb() -> Profile {
        static P: OnceLock<Profile> = OnceLock::new();
        P.get_or_init(|| Profile::rgb(&Primaries::SRGB, Curve::Identity, "Linear sRGB").expect("builds")).clone()
    }

    /// Display P3: DCI-P3 primaries, D65 white, the sRGB curve (what recent Macs and phones show).
    pub fn display_p3() -> Profile {
        static P: OnceLock<Profile> = OnceLock::new();
        P.get_or_init(|| Profile::rgb(&Primaries::DISPLAY_P3, Curve::srgb(), "Display P3").expect("builds")).clone()
    }

    /// An RGB profile from chromaticities and one curve for the three channels. The colorants are the primaries
    /// scaled so that equal linear values give the white point, then adapted from that white to D50 with the
    /// Bradford transform; the profile is written as an ICC version 4 display profile (its `chad` tag the
    /// adaptation) and read back, so its matrix and curve are what the ICC's fixed point holds. Errors: a
    /// chromaticity whose y is 0 or not finite, or primaries that make no colour space (a matrix that cannot be
    /// inverted); a curve that cannot be written (a sampled curve of over 2^20 samples, a parametric kind over 4).
    ///
    /// ```
    /// use brightkiln::imaging::color::{Curve, Primaries, Profile};
    /// let p = Profile::rgb(&Primaries::SRGB, Curve::Gamma(2.2), "sRGB primaries, gamma 2.2").unwrap();
    /// assert_eq!(p.name(), "sRGB primaries, gamma 2.2");
    /// assert_eq!(p.version(), (4, 4));
    /// ```
    pub fn rgb(p: &Primaries, curve: Curve, name: &str) -> Result<Profile, ImagingError> {
        let xyz = |c: [f64; 2]| -> Result<[f64; 3], ImagingError> {
            if !(c[0].is_finite() && c[1].is_finite()) || c[1] == 0.0 {
                return Err(ImagingError::invalid("a chromaticity's y must be finite and not 0"));
            }
            Ok([c[0] / c[1], 1.0, (1.0 - c[0] - c[1]) / c[1]])
        };
        let (w, r, g, b) = (xyz(p.white)?, xyz(p.red)?, xyz(p.green)?, xyz(p.blue)?);
        let prim = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
        let inv = invert(&prim).ok_or_else(|| ImagingError::invalid("these primaries make no colour space"))?;
        let s = mul_vec(&inv, &w);
        let native = [0, 1, 2].map(|i| [prim[i][0] * s[0], prim[i][1] * s[1], prim[i][2] * s[2]]);
        let chad = bradford(&w, &D50);
        let m = mul(&chad, &native);
        let bytes = icc::write(&icc::Build {
            name,
            colors: Colors::Rgb { m, curves: [curve.clone(), curve.clone(), curve] },
            chad,
        })?;
        Profile::parse(&bytes)
    }

    /// A grey profile with this curve (linear grey is the luminance of D50 white), written as an ICC version 4
    /// display profile and read back.
    ///
    /// ```
    /// use brightkiln::imaging::color::{Curve, Profile};
    /// let g = Profile::grey(Curve::srgb(), "Grey sRGB curve").unwrap();
    /// assert!(g.is_grey());
    /// ```
    pub fn grey(curve: Curve, name: &str) -> Result<Profile, ImagingError> {
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let bytes = icc::write(&icc::Build { name, colors: Colors::Grey { curve }, chad: id })?;
        Profile::parse(&bytes)
    }

    /// The profile an image's metadata gives, in the order the PNG specification sets: the ICC profile; else sRGB
    /// when it has an sRGB rendering intent (the `sRGB` chunk); else its chromaticities (sRGB's when it has only a
    /// gamma) with a curve `x^(100000 / gamma)` (the sRGB curve when it has chromaticities and no gamma); else none
    /// (most software then takes sRGB). Errors: an ICC profile [`Profile::parse`] refuses, or a gamma of 0.
    ///
    /// ```
    /// use brightkiln::imaging::color::Profile;
    /// use brightkiln::imaging::ImageMeta;
    /// assert_eq!(Profile::from_meta(&ImageMeta::default()).unwrap(), None);
    /// let m = ImageMeta { gamma: Some(100_000), ..ImageMeta::default() };
    /// assert_eq!(Profile::from_meta(&m).unwrap(), Some(Profile::linear_srgb()));
    /// ```
    pub fn from_meta(meta: &ImageMeta) -> Result<Option<Profile>, ImagingError> {
        if let Some(p) = &meta.icc {
            return Profile::parse(&p.data).map(Some);
        }
        if meta.srgb_intent.is_some() {
            return Ok(Some(Profile::srgb()));
        }
        let curve = match meta.gamma {
            Some(0) => return Err(ImagingError::invalid("a gamma of 0")),
            Some(100_000) => Some(Curve::Identity),
            Some(g) => Some(Curve::Gamma(100_000.0 / g as f64)),
            None => None,
        };
        if curve.is_none() && meta.chromaticities.is_none() {
            return Ok(None);
        }
        let prim = meta.chromaticities.as_ref().map_or(Primaries::SRGB, Primaries::from_chromaticities);
        let name = if meta.chromaticities.is_some() { "PNG chromaticities" } else { "sRGB primaries" };
        let p = Profile::rgb(&prim, curve.unwrap_or_else(Curve::srgb), name)?;
        Ok(Some(p))
    }

    /// The profile's ICC bytes (as read, or as built).
    pub fn icc(&self) -> &[u8] {
        &self.inner.icc
    }

    /// The profile as image metadata holds it, to embed in a file.
    pub fn to_meta(&self) -> IccProfile {
        IccProfile { name: self.inner.name.clone(), data: self.inner.icc.clone() }
    }

    /// Its description (the `desc` tag; empty when it has none or it cannot be read).
    pub fn name(&self) -> &str {
        &self.inner.name
    }

    /// The ICC version, major and minor (`(2, 1)`, `(4, 4)`, ...).
    pub fn version(&self) -> (u8, u8) {
        self.inner.version
    }

    /// Whether it is a grey profile.
    pub fn is_grey(&self) -> bool {
        matches!(self.inner.colors, Colors::Grey { .. })
    }

    /// The colorant matrix of an RGB profile: linear RGB to D50 XYZ, rows X, Y, Z.
    pub fn matrix(&self) -> Option<[[f64; 3]; 3]> {
        match &self.inner.colors {
            Colors::Rgb { m, .. } => Some(*m),
            Colors::Grey { .. } => None,
        }
    }

    /// The curves: three for an RGB profile (red, green, blue), one for grey.
    pub fn curves(&self) -> Vec<Curve> {
        match &self.inner.colors {
            Colors::Rgb { curves, .. } => curves.to_vec(),
            Colors::Grey { curve } => vec![curve.clone()],
        }
    }

    /// A 64-bit FNV-1a hash of the ICC bytes: equal for equal bytes (profiles that compare equal can differ).
    pub fn fingerprint(&self) -> u64 {
        self.inner.fingerprint
    }

    pub(crate) fn colors(&self) -> &Colors {
        &self.inner.colors
    }

    /// Whether `o` is this very profile or maps colours the same way.
    pub(crate) fn same(&self, o: &Profile) -> bool {
        self == o
    }
}

/// What an ICC profile's header says, read without refusing kinds brightkiln cannot apply.
///
/// ```
/// use brightkiln::imaging::color::{Profile, ProfileInfo};
/// let i = ProfileInfo::read(Profile::srgb().icc()).unwrap();
/// assert_eq!((i.class.as_str(), i.space.as_str(), i.pcs.as_str()), ("mntr", "RGB ", "XYZ "));
/// assert!(i.supported);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileInfo {
    /// The version, major and minor.
    pub version: (u8, u8),
    /// The class signature (`"mntr"`, `"scnr"`, `"prtr"`, `"link"`, `"spac"`, `"abst"`, `"nmcl"`).
    pub class: String,
    /// The data colour space signature (`"RGB "`, `"GRAY"`, `"CMYK"`, `"Lab "`, ...).
    pub space: String,
    /// The connection space signature (`"XYZ "` or `"Lab "`).
    pub pcs: String,
    /// Its description (empty when there is none or it cannot be read).
    pub name: String,
    /// Whether [`Profile::parse`] reads it.
    pub supported: bool,
    /// Why not, when it does not.
    pub reason: String,
}

impl ProfileInfo {
    /// Reads the header and the description. Errors only when the bytes are not an ICC profile at all (too short,
    /// a size past the end, no `acsp` signature).
    pub fn read(bytes: &[u8]) -> Result<ProfileInfo, ImagingError> {
        icc::info(bytes)
    }
}

// ---- small linear algebra, in the order the documentation gives -------------------------------------------------

pub(crate) type M3 = [[f64; 3]; 3];

/// The inverse by the adjugate over the determinant (`None` when the determinant is 0 or not finite).
pub(crate) fn invert(m: &M3) -> Option<M3> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let (ca, cb, cc) = (e * i - f * h, f * g - d * i, d * h - e * g);
    let det = a * ca + b * cb + c * cc;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let r = [
        [ca / det, (c * h - b * i) / det, (b * f - c * e) / det],
        [cb / det, (a * i - c * g) / det, (c * d - a * f) / det],
        [cc / det, (b * g - a * h) / det, (a * e - b * d) / det],
    ];
    r.iter().flatten().all(|v| v.is_finite()).then_some(r)
}

/// `a · b`, each entry summed over k = 0, 1, 2 in order.
pub(crate) fn mul(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for (ri, ai) in r.iter_mut().zip(a) {
        for (j, v) in ri.iter_mut().enumerate() {
            *v = ai[0] * b[0][j] + ai[1] * b[1][j] + ai[2] * b[2][j];
        }
    }
    r
}

/// `m · v`.
pub(crate) fn mul_vec(m: &M3, v: &[f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

/// The Bradford adaptation from white `src` to white `dst` (XYZ): `B⁻¹ · diag(B dst / B src) · B`.
pub(crate) fn bradford(src: &[f64; 3], dst: &[f64; 3]) -> M3 {
    let b = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let bi = invert(&b).expect("Bradford inverts");
    let (s, d) = (mul_vec(&b, src), mul_vec(&b, dst));
    let diag = [[d[0] / s[0], 0.0, 0.0], [0.0, d[1] / s[1], 0.0], [0.0, 0.0, d[2] / s[2]]];
    mul(&bi, &mul(&diag, &b))
}

pub(crate) fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests;
