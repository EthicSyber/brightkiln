//! The text of the editing tools' options (0.34 2b, 2c): the magic wand and colour range settings, selection ops
//! and combines, read by session scripts and, on their own, by the C and Python calls (one JSON object each).

use super::io::{text_names, Obj};
use super::options::read_obj;
use crate::data::DataError;
use crate::imaging::doc::{ColorRange, Combine, LayerId, LayerSource, Sample, Wand};

text_names!(Combine, "combine", {
    Combine::Replace => "replace",
    Combine::Add => "add",
    Combine::Subtract => "subtract",
    Combine::Intersect => "intersect",
});

text_names!(LayerSource, "layer source", {
    LayerSource::Alpha => "alpha",
    LayerSource::Mask => "mask",
});

/// A sample as its layer's id (`layer`, 0 or left out: the merged image).
pub(crate) fn sample_field(o: &mut Obj<'_, '_, '_>, s: &mut Sample) {
    let mut layer = match s {
        Sample::Layer(id) => id.get(),
        _ => 0,
    };
    o.opt("layer", &mut layer, &0);
    *s = if layer == 0 { Sample::Merged } else { Sample::Layer(LayerId::from_u64(layer)) };
}

/// The wand's settings besides its pixel.
pub(crate) fn wand_opts(o: &mut Obj<'_, '_, '_>, v: &mut Wand) {
    let d = Wand::default();
    o.opt("tolerance", &mut v.tolerance, &d.tolerance);
    o.opt("contiguous", &mut v.contiguous, &d.contiguous);
    o.opt("diagonal", &mut v.diagonal, &d.diagonal);
    sample_field(o, &mut v.sample);
    let t = v.tolerance;
    o.check("tolerance", t.is_finite() && (0.0..=255.0).contains(&t), "a tolerance is 0 to 255");
}

/// The wand with its pixel.
pub(crate) fn wand_fields(o: &mut Obj<'_, '_, '_>, v: &mut Wand) {
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
    wand_opts(o, v);
}

/// A colour range's settings.
pub(crate) fn range_fields(o: &mut Obj<'_, '_, '_>, v: &mut ColorRange) {
    let d = ColorRange::default();
    o.req("color", &mut v.color);
    o.opt("tolerance", &mut v.tolerance, &d.tolerance);
    o.opt("softness", &mut v.softness, &d.softness);
    sample_field(o, &mut v.sample);
    let ok = v.color.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c));
    o.check("color", ok, "a colour's samples are 0 to 1");
    for (k, t) in [("tolerance", v.tolerance), ("softness", v.softness)] {
        o.check(k, t.is_finite() && (0.0..=255.0).contains(&t), "0 to 255");
    }
}

super::io::text_struct!(Wand, wand_fields);
super::io::text_struct!(ColorRange, range_fields);

/// The wand's settings from option text (its pixel given apart).
pub(crate) fn wand_from_text(text: &str, x: i32, y: i32) -> Result<Wand, DataError> {
    read_obj(text, Wand { x, y, ..Wand::default() }, wand_opts)
}

/// A colour range from option text.
pub(crate) fn range_from_text(text: &str) -> Result<ColorRange, DataError> {
    read_obj(text, ColorRange::default(), range_fields)
}
