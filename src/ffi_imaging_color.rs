//! The C API for colour management (0.34): ICC profiles (`bk_img_profile_*`: read, built in, built from
//! primaries and a curve, described, from an image's metadata), transforms between them (`bk_img_transform_*`, on
//! rasters and on packed pixels), a document's working profile and linear light (`bk_img_doc_profile`,
//! `bk_img_doc_assign_profile`, `bk_img_doc_convert_profile`, `bk_img_doc_linear_light`,
//! `bk_img_doc_set_linear_light`), a canvas view's display profile (`bk_img_view_set_display_profile`,
//! `bk_img_view_display_color`) and a colour picker's display map (`bk_ui_set_color_picker_display`).
//!
//! Profiles and transforms are handles; both are immutable once made, so one handle may be used from any thread.
//! The `convert_profile` step and the profile options of loading and exporting take profiles as text (a built-in
//! name or `{"icc": base64}`), as every option text does.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{lock, out};
use crate::ffi_ecs::{add, find, Table};
use crate::ffi_imaging::{
    bad, copy_out, ctl, free_keep, ierr, input, irun, meta_or_default, new_raster, opt_text, pixel_format, raster,
    BkControl, BkImgMeta, BkImgPixelFormat, BkImgRaster,
};
use crate::ffi_imaging_doc::{doc, with_doc, with_hist, BkImgDoc};
use crate::ffi_imaging_doc_view::VIEWS;
use crate::ffi_ui::BkUi;
use crate::imaging::color::{Curve, Primaries, Profile, ProfileInfo, Transform};
use crate::imaging::Runner;
use crate::BK_OK;
use std::os::raw::c_char;
use std::sync::{Arc, Mutex};

/// A curve that is `y = x` ([`BkImgCurve`]'s `kind`).
pub const BK_IMG_CURVE_IDENTITY: u32 = 0;
/// A curve `y = x^g`, `g` in `params[0]`.
pub const BK_IMG_CURVE_GAMMA: u32 = 1;
/// A curve of `count` samples (0 to 65535) spread evenly over 0..1, interpolated linearly.
pub const BK_IMG_CURVE_SAMPLED: u32 = 2;
/// An ICC parametric curve: function `para` (1 to 4) of `params` `g, a, b, c, d, e, f`.
pub const BK_IMG_CURVE_PARAMETRIC: u32 = 3;

/// An ICC colour profile brightkiln can apply (RGB matrix/TRC or grey TRC). Free with `bk_img_profile_free`.
#[allow(dead_code)]
pub struct BkImgProfile {
    _private: [u8; 0],
}

/// A colour transform from one profile to another (relative colorimetric). Free with `bk_img_transform_free`.
#[allow(dead_code)]
pub struct BkImgTransform {
    _private: [u8; 0],
}

/// A tone curve: how a stored value (0 to 1) maps to linear light.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgCurve {
    /// `BK_IMG_CURVE_*`.
    pub kind: u32,
    /// The parametric function (1 to 4) of a `BK_IMG_CURVE_PARAMETRIC` curve.
    pub para: u32,
    /// The gamma (`params[0]`) or the parametric curve's `g, a, b, c, d, e, f` (unused ones 0).
    pub params: [f64; 7],
    /// A sampled curve's samples (given to the library; null when a curve is read: see `bk_img_profile_curve`).
    pub samples: *const u16,
    /// How many samples (at least 2 for a sampled curve).
    pub count: usize,
}

/// CIE x, y chromaticities of a white point and three primaries (`bk_img_profile_rgb`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgPrimaries {
    /// The white point's x, y.
    pub white: [f64; 2],
    /// Red's x, y.
    pub red: [f64; 2],
    /// Green's x, y.
    pub green: [f64; 2],
    /// Blue's x, y.
    pub blue: [f64; 2],
}

/// What a profile is (`bk_img_profile_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgProfileInfo {
    /// The ICC version, major and minor.
    pub major: u8,
    /// See `major`.
    pub minor: u8,
    /// 1 for a grey profile, 0 for an RGB one.
    pub grey: u8,
    /// How many tone curves (1 or 3).
    pub curves: u8,
    /// Linear RGB to D50 XYZ, rows X, Y, Z (an RGB profile's colorants; zeros for a grey one).
    pub matrix: [f64; 9],
    /// The FNV-1a of the profile's bytes (two profiles mapping colours alike can have other bytes).
    pub fingerprint: u64,
}

/// What an ICC profile's header says, read without refusing kinds brightkiln cannot apply (`bk_img_icc_header`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgIccHeader {
    /// The ICC version, major and minor.
    pub major: u8,
    /// See `major`.
    pub minor: u8,
    /// 1 when `bk_img_profile_parse` reads it.
    pub supported: u8,
    /// Unused (0).
    pub reserved: u8,
    /// The class signature (`mntr`, `scnr`, `prtr`, `link`, ...).
    pub device_class: [u8; 4],
    /// The data colour space signature (`RGB `, `GRAY`, `CMYK`, `Lab `, ...).
    pub space: [u8; 4],
    /// The connection space signature (`XYZ ` or `Lab `).
    pub pcs: [u8; 4],
}

static PROFILES: Mutex<Option<Table<Profile>>> = Mutex::new(None);
static TRANSFORMS: Mutex<Option<Table<Transform>>> = Mutex::new(None);

// ------------------------------------------------------------------ helpers

pub(crate) fn profile(h: *const BkImgProfile) -> Result<Profile, i32> {
    let s = find(&PROFILES, h as usize, "profile")?;
    let p = lock(&s).clone();
    Ok(p)
}

/// A profile handle that may be null (`None`).
fn opt_profile(h: *const BkImgProfile) -> Result<Option<Profile>, i32> {
    if h.is_null() {
        Ok(None)
    } else {
        profile(h).map(Some)
    }
}

fn transform(h: *const BkImgTransform) -> Result<Transform, i32> {
    let s = find(&TRANSFORMS, h as usize, "transform")?;
    let t = lock(&s).clone();
    Ok(t)
}

pub(crate) fn new_profile(p: Profile, o: *mut *mut BkImgProfile) -> Result<i32, i32> {
    *out(o, "the new profile")? = add(&PROFILES, p) as *mut BkImgProfile;
    Ok(BK_OK)
}

/// A curve given from C.
fn curve_in(c: *const BkImgCurve) -> Result<Curve, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let c = (unsafe { c.as_ref() }).ok_or_else(|| crate::ffi_collide::fail(crate::BK_ERR_NULL, "the curve is null"))?;
    let fin =
        |v: f64, what: &str| if v.is_finite() { Ok(v) } else { Err(bad(format!("the curve's {what} is not finite"))) };
    match c.kind {
        BK_IMG_CURVE_IDENTITY => Ok(Curve::Identity),
        BK_IMG_CURVE_GAMMA => {
            let g = fin(c.params[0], "gamma")?;
            if g <= 0.0 {
                return Err(bad("a curve's gamma is above 0"));
            }
            Ok(Curve::Gamma(g))
        }
        BK_IMG_CURVE_SAMPLED => {
            if c.count < 2 {
                return Err(bad("a sampled curve has at least 2 samples"));
            }
            if c.count > 1 << 20 {
                return Err(bad("a sampled curve has at most 2^20 samples"));
            }
            if c.samples.is_null() {
                return Err(crate::ffi_collide::fail(crate::BK_ERR_NULL, "the curve's samples are null"));
            }
            // SAFETY: the caller promises `count` readable samples at a non-null pointer.
            let s = unsafe { std::slice::from_raw_parts(c.samples, c.count) };
            Ok(Curve::Sampled(Arc::from(s)))
        }
        BK_IMG_CURVE_PARAMETRIC => {
            if !(1..=4).contains(&c.para) {
                return Err(bad(format!("a parametric curve's function is 1 to 4, not {}", c.para)));
            }
            for p in c.params {
                fin(p, "parameter")?;
            }
            Ok(Curve::Parametric { kind: c.para as u8, params: c.params })
        }
        k => Err(bad(format!("{k} is not a BK_IMG_CURVE_* kind"))),
    }
}

/// A curve described for C (a sampled curve's samples copied out apart).
fn curve_c(c: &Curve) -> BkImgCurve {
    let mut o =
        BkImgCurve { kind: BK_IMG_CURVE_IDENTITY, para: 0, params: [0.0; 7], samples: std::ptr::null(), count: 0 };
    match c {
        Curve::Identity => {}
        Curve::Gamma(g) => {
            o.kind = BK_IMG_CURVE_GAMMA;
            o.params[0] = *g;
        }
        Curve::Sampled(s) => {
            o.kind = BK_IMG_CURVE_SAMPLED;
            o.count = s.len();
        }
        Curve::Parametric { kind, params } => {
            o.kind = BK_IMG_CURVE_PARAMETRIC;
            o.para = *kind as u32;
            o.params = *params;
        }
    }
    o
}

fn name_in<'a>(p: *const c_char, len: usize) -> Result<&'a str, i32> {
    Ok(opt_text(p, len, "profile name")?.unwrap_or(""))
}

// ------------------------------------------------------------------ profiles

/// Reads an ICC profile of `len` bytes (version 2 or 4, RGB matrix/TRC or grey TRC) into `*out_profile`. Other kinds
/// (lookup tables, CMYK, Lab, device links, ...) fail with `BK_IMG_ERR_FORMAT`, saying which; any bytes are safe
/// to give.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_parse(data: *const u8, len: usize, out_profile: *mut *mut BkImgProfile) -> i32 {
    irun(|| {
        let b = input(data, len, "profile data")?;
        new_profile(Profile::parse(b).map_err(ierr)?, out_profile)
    })
}

/// A built-in profile by name: `"srgb"`, `"linear_srgb"` or `"display_p3"`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_builtin(
    name: *const c_char,
    len: usize,
    out_profile: *mut *mut BkImgProfile,
) -> i32 {
    irun(|| {
        let n = opt_text(name, len, "profile name")?.ok_or_else(|| bad("a built-in profile needs a name"))?;
        let p = match n {
            "srgb" => Profile::srgb(),
            "linear_srgb" => Profile::linear_srgb(),
            "display_p3" => Profile::display_p3(),
            _ => return Err(bad(format!("no built-in profile \"{n}\" (srgb, linear_srgb, display_p3)"))),
        };
        new_profile(p, out_profile)
    })
}

/// An RGB profile from chromaticities and one curve for the three channels, named `name` (UTF-8, may be empty),
/// written as an ICC version 4 display profile and read back. Fails for a chromaticity whose y is 0 or not finite,
/// primaries that make no colour space, or a curve that cannot be written.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_rgb(
    primaries: *const BkImgPrimaries,
    curve: *const BkImgCurve,
    name: *const c_char,
    name_len: usize,
    out_profile: *mut *mut BkImgProfile,
) -> i32 {
    irun(|| {
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let p = (unsafe { primaries.as_ref() })
            .ok_or_else(|| crate::ffi_collide::fail(crate::BK_ERR_NULL, "the primaries are null"))?;
        let pr = Primaries { white: p.white, red: p.red, green: p.green, blue: p.blue };
        new_profile(Profile::rgb(&pr, curve_in(curve)?, name_in(name, name_len)?).map_err(ierr)?, out_profile)
    })
}

/// A grey profile with this curve, named `name`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_grey(
    curve: *const BkImgCurve,
    name: *const c_char,
    name_len: usize,
    out_profile: *mut *mut BkImgProfile,
) -> i32 {
    irun(|| new_profile(Profile::grey(curve_in(curve)?, name_in(name, name_len)?).map_err(ierr)?, out_profile))
}

/// The profile an image's metadata gives (its ICC profile; else the sRGB chunk; else gamma and chromaticities):
/// 1 with it in `*out_profile`, 0 when the metadata gives none (`*out_profile` null; most software then takes sRGB).
/// Fails for an ICC profile `bk_img_profile_parse` refuses.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_from_meta(meta: *const BkImgMeta, out_profile: *mut *mut BkImgProfile) -> i32 {
    irun(|| {
        let m = meta_or_default(meta)?;
        match Profile::from_meta(&m).map_err(ierr)? {
            Some(p) => new_profile(p, out_profile).map(|_| 1),
            None => {
                *out(out_profile, "the profile")? = std::ptr::null_mut();
                Ok(0)
            }
        }
    })
}

/// Frees a profile (transforms, documents and views using it keep their own).
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_free(profile: *mut BkImgProfile) -> i32 {
    free_keep(&PROFILES, profile as usize, "profile")
}

/// The profile's ICC bytes (up to `cap` into `buf`, the full length in `*len`), to embed or save.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_icc(
    profile: *const BkImgProfile,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        copy_out(profile_of(profile)?.icc(), buf, cap, len);
        Ok(BK_OK)
    })
}

fn profile_of(h: *const BkImgProfile) -> Result<Profile, i32> {
    profile(h)
}

/// The profile's description (UTF-8; up to `cap` bytes into `buf`, the full length in `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_name(
    profile: *const BkImgProfile,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        copy_out(profile_of(profile)?.name().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The profile's version, kind, matrix, curve count and fingerprint.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_info(profile: *const BkImgProfile, info: *mut BkImgProfileInfo) -> i32 {
    irun(|| {
        let p = profile_of(profile)?;
        let o = out(info, "the info")?;
        let (major, minor) = p.version();
        let mut matrix = [0.0; 9];
        if let Some(m) = p.matrix() {
            for (i, row) in m.iter().enumerate() {
                matrix[3 * i..3 * i + 3].copy_from_slice(row);
            }
        }
        *o = BkImgProfileInfo {
            major,
            minor,
            grey: p.is_grey() as u8,
            curves: p.curves().len() as u8,
            matrix,
            fingerprint: p.fingerprint(),
        };
        Ok(BK_OK)
    })
}

/// Curve `index` (0 to 2 for red, green, blue; 0 for grey) into `*curve`; a sampled curve's samples (up to `cap`)
/// into `samples` (`curve->count` is their full number; `curve->samples` is left null).
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_curve(
    profile: *const BkImgProfile,
    index: usize,
    curve: *mut BkImgCurve,
    samples: *mut u16,
    cap: usize,
) -> i32 {
    irun(|| {
        let cs = profile_of(profile)?.curves();
        let c = cs.get(index).ok_or_else(|| bad(format!("the profile has {} curves, not {}", cs.len(), index + 1)))?;
        *out(curve, "the curve")? = curve_c(c);
        if let Curve::Sampled(s) = c {
            if !samples.is_null() {
                let n = cap.min(s.len());
                // SAFETY: the caller promises `cap` writable samples at a non-null pointer.
                unsafe { std::slice::from_raw_parts_mut(samples, n) }.copy_from_slice(&s[..n]);
            }
        }
        Ok(BK_OK)
    })
}

/// 1 when two profiles map colours the same way (the same colorants and curves, whatever their names), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_profile_equal(a: *const BkImgProfile, b: *const BkImgProfile) -> i32 {
    irun(|| Ok((profile_of(a)? == profile_of(b)?) as i32))
}

/// Describes any ICC profile's header (`len` bytes) without refusing kinds brightkiln cannot apply; its
/// description (UTF-8, up to `cap` bytes into `name`, the full length in `*name_len`; may be null with 0). Fails
/// only for bytes that are not an ICC profile at all.
#[no_mangle]
pub unsafe extern "C" fn bk_img_icc_header(
    data: *const u8,
    len: usize,
    header: *mut BkImgIccHeader,
    name: *mut u8,
    cap: usize,
    name_len: *mut usize,
) -> i32 {
    irun(|| {
        let i = ProfileInfo::read(input(data, len, "profile data")?).map_err(ierr)?;
        let sig = |s: &str| {
            let mut o = [b' '; 4];
            for (d, c) in o.iter_mut().zip(s.bytes()) {
                *d = c;
            }
            o
        };
        *out(header, "the header")? = BkImgIccHeader {
            major: i.version.0,
            minor: i.version.1,
            supported: i.supported as u8,
            reserved: 0,
            device_class: sig(&i.class),
            space: sig(&i.space),
            pcs: sig(&i.pcs),
        };
        if !name_len.is_null() || !name.is_null() {
            copy_out(i.name.as_bytes(), name, cap, name_len);
        }
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ transforms

/// The transform from `src` to `dst` into `*out_transform`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_transform_new(
    src: *const BkImgProfile,
    dst: *const BkImgProfile,
    out_transform: *mut *mut BkImgTransform,
) -> i32 {
    irun(|| {
        let t = Transform::new(&profile_of(src)?, &profile_of(dst)?).map_err(ierr)?;
        *out(out_transform, "the new transform")? = add(&TRANSFORMS, t) as *mut BkImgTransform;
        Ok(BK_OK)
    })
}

/// Frees a transform.
#[no_mangle]
pub unsafe extern "C" fn bk_img_transform_free(transform: *mut BkImgTransform) -> i32 {
    free_keep(&TRANSFORMS, transform as usize, "transform")
}

/// 1 when the two profiles compare equal (applying it changes nothing), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_transform_is_identity(transform: *const BkImgTransform) -> i32 {
    irun(|| Ok(transform_of(transform)?.is_identity() as i32))
}

fn transform_of(h: *const BkImgTransform) -> Result<Transform, i32> {
    transform(h)
}

/// A transform handle as a display map (null: none), for the browser's thumbnails (0.34).
pub(crate) fn transform_map(h: *const BkImgTransform) -> Result<Option<Arc<dyn crate::ui::ColorMap>>, i32> {
    if h.is_null() {
        return Ok(None);
    }
    Ok(Some(Arc::new(transform(h)?)))
}

/// A raster transformed into a new raster `*out` (its size, depth and colour-space tag kept; grey becomes RGB
/// with an RGB destination and RGB grey with a grey one), on the control's threads (null: one per core).
#[no_mangle]
pub unsafe extern "C" fn bk_img_transform_apply(
    transform: *const BkImgTransform,
    img: *const BkImgRaster,
    control: *const BkControl,
    out_result: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let t = transform_of(transform)?;
        let r = raster(img)?;
        let (threads, cancel) = ctl(control)?;
        let mut runner = Runner::new(threads);
        if let Some(c) = cancel {
            runner = runner.with_cancel(c);
        }
        let o = t.apply(&r, &runner).map_err(ierr)?;
        *out(out_result, "the result")? = new_raster(o);
        Ok(BK_OK)
    })
}

/// Transforms `len` bytes of packed pixels of format `fmt` in place. The mode must stay as it is (RGB or RGBA
/// between RGB profiles, grey or grey and alpha between grey profiles); indexed and CMYK are refused.
#[no_mangle]
pub unsafe extern "C" fn bk_img_transform_apply_pixels(
    transform: *const BkImgTransform,
    fmt: *const BkImgPixelFormat,
    data: *mut u8,
    len: usize,
) -> i32 {
    irun(|| {
        let t = transform_of(transform)?;
        let f = pixel_format(fmt)?;
        let d = crate::ffi_imaging::output(data, len, "pixels")?;
        t.apply_pixels(f, d).map_err(ierr)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ documents

/// The document's working profile (its metadata's; sRGB when none) into `*out_profile`. Fails, changing nothing,
/// for a profile in the metadata that brightkiln does not apply.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_profile(doc: *const BkImgDoc, out_profile: *mut *mut BkImgProfile) -> i32 {
    with_doc(doc, |d| new_profile(d.profile().map_err(ierr)?, out_profile))
}

/// Assigns a profile (null: none, so sRGB): the colours the pixels mean change, their values do not. A step
/// named `"assign profile"` when the history is on.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_assign_profile(doc: *mut BkImgDoc, profile: *const BkImgProfile) -> i32 {
    let p = match irun_value(|| opt_profile(profile)) {
        Ok(p) => p,
        Err(e) => return e,
    };
    with_hist(doc, |h| h.assign_profile(p.as_ref()).map(|_| BK_OK).map_err(ierr))
}

/// Converts the document to a profile: every pixel layer's pixels and text colour go from the working profile to
/// `profile`, which is then assigned. A step named `"convert to profile"` when the history is on.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_convert_profile(doc: *mut BkImgDoc, profile: *const BkImgProfile) -> i32 {
    let p = match profile_arg(profile) {
        Ok(p) => p,
        Err(e) => return e,
    };
    with_hist(doc, |h| h.convert_profile(&p).map(|_| BK_OK).map_err(ierr))
}

/// 1 when the document is drawn in linear light, 0 when on its stored values.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_linear_light(doc: *const BkImgDoc) -> i32 {
    with_doc(doc, |d| Ok(d.linear_light() as i32))
}

/// Draws the document in linear light (`on` 1) or on its stored values (0): layers composite, and painting,
/// gradients and resampling work, in the working profile's linear values. A step named `"linear light"` when
/// the history is on and the setting changes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_set_linear_light(doc: *mut BkImgDoc, on: u8) -> i32 {
    if on > 1 {
        return bad(format!("on is 0 or 1, not {on}"));
    }
    with_hist(doc, |h| h.set_linear_light(on == 1).map(|_| BK_OK).map_err(ierr))
}

fn profile_arg(h: *const BkImgProfile) -> Result<Profile, i32> {
    irun_value(|| profile(h))
}

/// Runs `f` as `irun` would, giving its value or the error code.
fn irun_value<T>(f: impl FnOnce() -> Result<T, i32>) -> Result<T, i32> {
    let mut v = None;
    let r = irun(|| {
        v = Some(f()?);
        Ok(BK_OK)
    });
    v.ok_or(r)
}

// ------------------------------------------------------------------ views and pickers

/// Draws the view's canvas through a monitor profile (null: none, the default, so the stored values are shown as
/// they are): each chunk is converted from the document's working profile to `profile`. The next
/// `bk_img_view_update` shows it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_set_display_profile(
    view: *mut crate::ffi_imaging_doc_view::BkImgView,
    profile: *const BkImgProfile,
) -> i32 {
    irun(|| {
        let p = opt_profile(profile)?;
        let s = find(&VIEWS, view as usize, "view")?;
        lock(&s).set_display_profile(p);
        Ok(BK_OK)
    })
}

/// The view's display profile: 1 with it in `*out_profile`, 0 when it has none (`*out_profile` null).
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_display_profile(
    view: *const crate::ffi_imaging_doc_view::BkImgView,
    out_profile: *mut *mut BkImgProfile,
) -> i32 {
    irun(|| {
        let s = find(&VIEWS, view as usize, "view")?;
        let p = lock(&s).display_profile().cloned();
        match p {
            Some(p) => new_profile(p, out_profile).map(|_| 1),
            None => {
                *out(out_profile, "the profile")? = std::ptr::null_mut();
                Ok(0)
            }
        }
    })
}

/// The 8-bit RGBA a swatch of a document colour should show in this view: `codes` (four codes at the document's
/// depth) through the view's display transform (as they are without a display profile) into `rgba`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_view_display_color(
    view: *mut crate::ffi_imaging_doc_view::BkImgView,
    doc: *const BkImgDoc,
    codes: *const u16,
    rgba: *mut u8,
) -> i32 {
    irun(|| {
        let d = doc_value(doc)?;
        let c = *crate::ffi_ui::read(codes as *const [u16; 4], "codes")?;
        let o = out(rgba as *mut [u8; 4], "the colour")?;
        let s = find(&VIEWS, view as usize, "view")?;
        *o = lock(&s).display_color(&d, c);
        Ok(BK_OK)
    })
}

fn doc_value(h: *const BkImgDoc) -> Result<crate::imaging::doc::Document, i32> {
    doc(h)
}

/// Draws a colour picker's square, strips and swatches through `transform` (null: as they are), so they show the
/// stored colours as a document's display would; its colour and fields stay the stored codes.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_color_picker_display(
    ui: *mut BkUi,
    id: u32,
    transform: *const BkImgTransform,
) -> i32 {
    let t = if transform.is_null() {
        None
    } else {
        match irun_value(|| transform_of(transform)) {
            Ok(t) => Some(t),
            Err(e) => return e,
        }
    };
    crate::ffi_ui::with(ui, |u| {
        let w = crate::ffi_ui::live(u, id)?;
        let map = t.map(|t| Arc::new(t) as Arc<dyn crate::ui::ColorMap>);
        crate::ffi_ui::ok(u.set_color_picker_display(w, map))
    })
}

/// Shows a thumbnail grid's thumbnails through `transform` (null: as they are): each copy is mapped when it is made,
/// so a new transform (or none) drops the copies and the items that show are asked for again (0.34).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_thumbnail_display(ui: *mut BkUi, id: u32, transform: *const BkImgTransform) -> i32 {
    let t = if transform.is_null() {
        None
    } else {
        match irun_value(|| transform_of(transform)) {
            Ok(t) => Some(t),
            Err(e) => return e,
        }
    };
    crate::ffi_ui::with(ui, |u| {
        let w = crate::ffi_ui::live(u, id)?;
        let map = t.map(|t| Arc::new(t) as Arc<dyn crate::ui::ColorMap>);
        crate::ffi_ui::ok(u.set_thumbnail_display(w, map))
    })
}
