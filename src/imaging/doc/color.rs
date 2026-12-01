//! A document's colour profile: the working profile, assigning one and converting to one (0.34 4a2).

use super::text::sync_texts;
use super::{Content, Document, Layer};
use crate::imaging::color::{Primaries, Profile, Transform};
use crate::imaging::{ImageMeta, ImagingError, PixelFormat, Raster, Runner};

/// An RGB profile standing for a grey one: sRGB's primaries and the grey profile's curve on every channel (grey
/// pixels keep their meaning exactly).
pub(crate) fn rgb_of_grey(p: &Profile) -> Result<Profile, ImagingError> {
    let curve = p.curves().remove(0);
    let name = if p.name().is_empty() { "Grey".to_string() } else { p.name().to_string() };
    Profile::rgb(&Primaries::SRGB, curve, &format!("{name} (RGB)"))
}

/// The profile `meta` gives a document: its own (a grey one as [`rgb_of_grey`]), else sRGB.
pub(crate) fn profile_of(meta: &ImageMeta) -> Result<Profile, ImagingError> {
    match Profile::from_meta(meta)? {
        None => Ok(Profile::srgb()),
        Some(p) if p.is_grey() => rgb_of_grey(&p),
        Some(p) => Ok(p),
    }
}

/// `meta` tagged with `p` (or untagged): the ICC profile set, the PNG colour tags cleared.
pub(crate) fn tag(meta: &mut ImageMeta, p: Option<&Profile>) {
    meta.icc = p.map(Profile::to_meta);
    meta.gamma = None;
    meta.chromaticities = None;
    meta.srgb_intent = None;
}

/// One straight RGBA colour (0 to 1) through a transform at 16-bit precision.
pub(crate) fn map_color(t: &Transform, c: [f32; 4]) -> [f32; 4] {
    let code = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
    let mut px: Vec<u8> = c.iter().flat_map(|&v| code(v).to_ne_bytes()).collect();
    if t.apply_pixels(PixelFormat::RGBA16, &mut px).is_err() {
        return c;
    }
    let mut out = c;
    for (o, b) in out.iter_mut().zip(px.as_chunks::<2>().0).take(3) {
        *o = u16::from_ne_bytes(*b) as f32 / 65535.0;
    }
    out
}

/// Every pixel layer's raster and every text layer's colour of `s`, all the way down, through `t`.
fn convert_layers(s: &mut [Layer], t: &Transform, runner: &Runner) -> Result<(), ImagingError> {
    for l in s {
        match &mut l.content {
            Content::Pixels { raster, .. } => *raster = t.apply(raster, runner)?,
            Content::Group { children, .. } => convert_layers(children, t, runner)?,
            Content::Text(tl) => tl.color = map_color(t, tl.color),
            Content::Adjustment(_) => {}
        }
    }
    Ok(())
}

impl Document {
    /// The working profile: the one the metadata gives ([`Profile::from_meta`]: the ICC profile, the sRGB chunk,
    /// gamma and chromaticities), sRGB when it gives none. A grey profile stands as an RGB profile of its curve
    /// (sRGB's primaries). Errors: a profile in the metadata that brightkiln does not apply (malformed, lookup
    /// tables, CMYK, ...); the document then keeps it as it is, and nothing converts its colours.
    ///
    /// ```
    /// use brightkiln::imaging::color::Profile;
    /// use brightkiln::imaging::doc::Document;
    /// use brightkiln::imaging::Depth;
    /// let mut d = Document::new(4, 4, Depth::U8).unwrap();
    /// assert_eq!(d.profile().unwrap(), Profile::srgb());
    /// d.assign_profile(Some(&Profile::display_p3())).unwrap();
    /// assert_eq!(d.profile().unwrap(), Profile::display_p3());
    /// assert_eq!(d.meta().icc.as_ref().unwrap().name, "Display P3");
    /// ```
    pub fn profile(&self) -> Result<Profile, ImagingError> {
        profile_of(&self.meta)
    }

    /// Assigns a profile (`None`: none, so sRGB): the metadata's ICC profile is set and its gamma,
    /// chromaticities and sRGB intent cleared; the pixels keep their values, so the colours they mean change. A
    /// grey profile is assigned as an RGB profile of its curve. No canvas tile changes (views showing the document
    /// through a display profile draw it again).
    pub fn assign_profile(&mut self, p: Option<&Profile>) -> Result<(), ImagingError> {
        let p = match p {
            Some(p) if p.is_grey() => Some(rgb_of_grey(p)?),
            p => p.cloned(),
        };
        tag(&mut self.meta, p.as_ref());
        Ok(())
    }

    /// Converts the document to a profile: every pixel layer's pixels and every text layer's colour go from the
    /// working profile to `to` ([`Transform`]), then `to` is assigned. Masks (coverage) and adjustment layers'
    /// settings are left as they are; each layer is converted on its own, so where layers blend the result can
    /// differ from converting the flattened image (as in every editor). `threads` 0 is one per core; the result
    /// does not depend on it. Errors: a working profile brightkiln does not apply (nothing changes); a grey `to` is
    /// converted to as an RGB profile of its curve.
    ///
    /// ```
    /// use brightkiln::imaging::color::Profile;
    /// use brightkiln::imaging::doc::{Document, Layer, RenderOptions};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    /// let mut d = Document::new(1, 1, Depth::U8).unwrap();
    /// d.push(Layer::pixels("red", Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255, 0, 0, 255]).unwrap())).unwrap();
    /// d.convert_profile(&Profile::display_p3(), 0).unwrap();
    /// assert_eq!(d.flatten(&RenderOptions::default()).unwrap().to_bytes(), vec![234, 51, 35, 255]);
    /// ```
    pub fn convert_profile(&mut self, to: &Profile, threads: usize) -> Result<(), ImagingError> {
        let to = if to.is_grey() { rgb_of_grey(to)? } else { to.clone() };
        let t = Transform::new(&self.profile()?, &to)?;
        if !t.is_identity() {
            let mut layers = self.layers.clone();
            convert_layers(&mut layers, &t, &Runner::new(threads))?;
            sync_texts(&mut layers, self.format())?;
            self.layers = layers;
            self.mark(vec![None]);
        }
        tag(&mut self.meta, Some(&to));
        Ok(())
    }
}

/// Converts `raster` with `meta` to `to` when its own profile can be applied (a grey raster's grey profile
/// included); `None` when it cannot (malformed or of a kind not applied), so the caller keeps it with a warning.
pub(crate) fn convert_image(raster: &Raster, meta: &ImageMeta, to: &Profile, threads: usize) -> Option<Raster> {
    let src = match Profile::from_meta(meta) {
        Ok(Some(p)) => p,
        Ok(None) => Profile::srgb(),
        Err(_) => return None,
    };
    let src = if src.is_grey() && raster.format().mode.has_color() { rgb_of_grey(&src).ok()? } else { src };
    let to = if to.is_grey() { rgb_of_grey(to).ok()? } else { to.clone() };
    Transform::new(&src, &to).ok()?.apply(raster, &Runner::new(threads)).ok()
}
