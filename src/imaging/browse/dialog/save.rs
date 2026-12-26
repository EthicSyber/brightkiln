//! The save dialog's rules: a name's extension and the format chosen, and each format's main options as inspector
//! properties.

use crate::imaging::doc::{Preview, PsdCompression, PsdGrey, SaveFormat};
use crate::imaging::{jpeg, png, tiff, webp, DiffusionKernel, Dither, EncodeOptions};
use crate::ui::{PropValue, Property, PropertySource};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The extension of a name typed (lowercase), if it has one that is not the whole name.
fn extension_of(name: &str) -> Option<String> {
    let ext = Path::new(name).extension()?.to_string_lossy().to_lowercase();
    (!ext.is_empty()).then_some(ext)
}

/// A name typed and the format chosen (an index into `formats`): a typed extension of one of the formats picks
/// that format and keeps the name; any other name gets the chosen format's usual extension added (a trailing dot
/// dropped first). Gives the name to write and the format's index.
pub(crate) fn resolve_name(name: &str, formats: &[SaveFormat], chosen: usize) -> (String, usize) {
    if let Some(ext) = extension_of(name) {
        if let Some(i) = formats.iter().position(|f| f.has_extension(&ext)) {
            return (name.to_string(), i);
        }
    }
    let ext = formats.get(chosen).map_or("", |f| f.extension());
    let stem = name.strip_suffix('.').unwrap_or(name);
    (if ext.is_empty() { stem.to_string() } else { format!("{stem}.{ext}") }, chosen)
}

/// A name after the format changed from `old` to `new`: an extension of `old` becomes `new`'s usual one; any other
/// name is kept.
pub(crate) fn rename_for(name: &str, old: &SaveFormat, new: &SaveFormat) -> String {
    match extension_of(name) {
        Some(ext) if old.has_extension(&ext) => {
            let stem = &name[..name.len() - ext.len() - 1];
            format!("{stem}.{}", new.extension())
        }
        _ => name.to_string(),
    }
}

/// The extension put after the name in the save dialog's field, followed while the user types: a whole name typed over the
/// stem (`sun.jpg` over `Untitled` in `Untitled.bkimage`) is then the name, not `sun.jpg.bkimage`.
#[derive(Default)]
pub(crate) struct OfferedExt {
    /// The extension with its dot, while it stands as it was put there.
    ext: Option<String>,
    /// The field's text after the user's last change in front of it.
    typed: Option<String>,
}

impl OfferedExt {
    /// After `text` was put in the field. A name with an offered extension in front of its last one (`a.png.bkimage`) is
    /// kept as it is, so that editing it does not change its format.
    pub(crate) fn put(text: &str, formats: &[SaveFormat]) -> OfferedExt {
        let known = |name: &str| extension_of(name).filter(|e| formats.iter().any(|f| f.has_extension(e)));
        let ext = known(text).map(|e| text[text.len() - e.len() - 1..].to_string());
        let ext = ext.filter(|e| known(&text[..text.len() - e.len()]).is_none());
        OfferedExt { ext, typed: None }
    }

    /// The user changed the field to `text`, the caret now at byte `caret`. A change that is not in front of the extension
    /// makes the extension the user's own.
    pub(crate) fn changed(&mut self, text: &str, caret: usize) {
        let before = self.ext.as_ref().is_some_and(|e| text.ends_with(e.as_str()) && caret <= text.len() - e.len());
        self.typed = before.then(|| text.to_string());
        if !before {
            self.ext = None;
        }
    }

    /// The name the field's `text` stands for: without the extension offered when what was typed in front of it has the
    /// extension of a format offered itself.
    pub(crate) fn name<'a>(&self, text: &'a str, formats: &[SaveFormat]) -> &'a str {
        let (Some(ext), Some(typed)) = (&self.ext, &self.typed) else { return text };
        match text.strip_suffix(ext.as_str()) {
            Some(stem)
                if typed == text
                    && extension_of(stem.trim()).is_some_and(|e| formats.iter().any(|f| f.has_extension(&e))) =>
            {
                stem
            }
            _ => text,
        }
    }
}

/// Why a name cannot be saved to (empty, `.` or `..`, a NUL, or a character Windows refuses there), if it cannot.
pub(crate) fn bad_name(name: &str) -> Option<&'static str> {
    let n = name.trim();
    if n.is_empty() {
        return Some("Type a name to save as.");
    }
    if n == "." || n == ".." {
        return Some("That name cannot be used.");
    }
    if n.contains('\0') {
        return Some("A name cannot hold a NUL character.");
    }
    if cfg!(windows) && n.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')) {
        return Some("A name cannot hold < > : \" | ? or *.");
    }
    None
}

/// Whether a format has options the dialog shows.
pub(crate) fn has_options(f: &SaveFormat) -> bool {
    !props(f).is_empty()
}

const SUBSAMPLINGS: [(&str, jpeg::Subsampling); 4] = [
    ("4:4:4", jpeg::Subsampling::S444),
    ("4:2:2", jpeg::Subsampling::S422),
    ("4:2:0", jpeg::Subsampling::S420),
    ("4:4:0", jpeg::Subsampling::S440),
];
const TIFFS: [(&str, tiff::Compression); 4] = [
    ("None", tiff::Compression::None),
    ("LZW", tiff::Compression::Lzw),
    ("Deflate", tiff::Compression::Deflate),
    ("PackBits", tiff::Compression::PackBits),
];
const PSDS: [(&str, PsdCompression); 3] =
    [("RLE", PsdCompression::Rle), ("Raw", PsdCompression::Raw), ("ZIP", PsdCompression::Zip)];
const GREYS: [(&str, PsdGrey); 3] =
    [("RGB", PsdGrey::Rgb), ("Grey when it can", PsdGrey::Auto), ("Grey", PsdGrey::Grey)];
const PNGS: [(&str, png::Compression); 3] =
    [("Fast", png::Compression::Fast), ("Default", png::Compression::Default), ("Small", png::Compression::Small)];
const DITHERS: [&str; 3] = ["None", "Floyd-Steinberg", "Ordered"];

/// A choice of `names`, the one equal to `value` picked; a value none names adds "Custom" (kept unless changed).
fn choice<T: PartialEq + Copy>(table: &[(&str, T)], value: T) -> PropValue {
    let mut names: Vec<&str> = table.iter().map(|t| t.0).collect();
    let index = table.iter().position(|t| t.1 == value).unwrap_or_else(|| {
        names.push("Custom");
        names.len() - 1
    });
    PropValue::choice(index, &names)
}

fn dither_index(d: Dither) -> Option<usize> {
    match d {
        Dither::None => Some(0),
        Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: false } => Some(1),
        Dither::Ordered { size: 8, amount: None } => Some(2),
        _ => None,
    }
}

/// A format's main options, as properties: keys 1 and up, in order.
pub(crate) fn props(f: &SaveFormat) -> Vec<Property> {
    let num = |v: f32, lo: f32, hi: f32| PropValue::number(v, lo, hi, 1.0);
    match f {
        SaveFormat::BkImage(o) => {
            let preview = match o.preview {
                Preview::None => 0,
                Preview::Thumbnail(256) => 1,
                Preview::Full => 2,
                Preview::Thumbnail(_) => 3,
            };
            let mut names = vec!["None", "Thumbnail (256)", "Full"];
            if preview == 3 {
                names.push("Custom");
            }
            vec![
                Property::new(1, "Compression level", num(o.level as f32, 0.0, 9.0)),
                Property::new(2, "Preview", PropValue::choice(preview, &names)),
            ]
        }
        SaveFormat::OpenRaster(o) => vec![Property::new(1, "Compression level", num(o.level as f32, 0.0, 9.0))],
        SaveFormat::Psd(o) => vec![
            Property::new(1, "Compression", choice(&PSDS, o.compression)),
            Property::new(2, "Colour", choice(&GREYS, o.grey)),
        ],
        SaveFormat::Image(x) => match &x.encode {
            EncodeOptions::Png(o) => {
                let c = match o.compression {
                    png::Compression::Custom { .. } => {
                        choice(&PNGS, png::Compression::Custom { level: 255, strategy: Default::default() })
                    }
                    c => choice(&PNGS, c),
                };
                vec![Property::new(1, "Compression", c), Property::new(2, "Interlaced", PropValue::Bool(o.interlace))]
            }
            EncodeOptions::Jpeg(o) => vec![
                Property::new(1, "Quality", num(o.quality as f32, 1.0, 100.0)),
                Property::new(2, "Chroma subsampling", choice(&SUBSAMPLINGS, o.subsampling)),
                Property::new(3, "Progressive", PropValue::Bool(o.progressive)),
            ],
            EncodeOptions::WebP(o) => {
                let lossy = o.lossy.as_ref();
                let quality = lossy.map_or(75.0, |l| l.quality.round());
                let (effort, max) = match lossy {
                    Some(l) => (l.effort, 6.0),
                    None => (o.effort, 9.0),
                };
                let mut q = Property::new(2, "Quality", num(quality, 0.0, 100.0));
                q.read_only = lossy.is_none();
                vec![
                    Property::new(1, "Lossless", PropValue::Bool(lossy.is_none())),
                    q,
                    Property::new(3, "Effort", num(effort as f32, 0.0, max)),
                ]
            }
            EncodeOptions::Tiff(o) => vec![Property::new(1, "Compression", choice(&TIFFS, o.compression))],
            EncodeOptions::Gif(o) => {
                let d = dither_index(o.quantize.dither);
                let mut names = DITHERS.to_vec();
                if d.is_none() {
                    names.push("Custom");
                }
                vec![
                    Property::new(1, "Colours", num(o.quantize.colors as f32, 2.0, 256.0)),
                    Property::new(2, "Dither", PropValue::choice(d.unwrap_or(3), &names)),
                ]
            }
            _ => Vec::new(),
        },
    }
}

/// Stores an edited property in the format's options; false when the value does not fit it (the row shows the
/// options as they are again).
pub(crate) fn set(f: &mut SaveFormat, key: u64, v: &PropValue) -> bool {
    let n = |v: &PropValue| match v {
        PropValue::Number { value, .. } if value.is_finite() => Some(value.round()),
        _ => None,
    };
    let pick = |v: &PropValue| match v {
        PropValue::Choice { index, .. } => Some(*index),
        _ => None,
    };
    let b = |v: &PropValue| match v {
        PropValue::Bool(b) => Some(*b),
        _ => None,
    };
    match (f, key) {
        (SaveFormat::BkImage(o), 1) => n(v).filter(|x| (0.0..=9.0).contains(x)).map(|x| o.level = x as u8).is_some(),
        (SaveFormat::BkImage(o), 2) => match pick(v) {
            Some(0) => (o.preview = Preview::None, true).1,
            Some(1) => (o.preview = Preview::Thumbnail(256), true).1,
            Some(2) => (o.preview = Preview::Full, true).1,
            _ => false,
        },
        (SaveFormat::OpenRaster(o), 1) => n(v).filter(|x| (0.0..=9.0).contains(x)).map(|x| o.level = x as u8).is_some(),
        (SaveFormat::Psd(o), 1) => pick(v).and_then(|i| PSDS.get(i)).map(|c| o.compression = c.1).is_some(),
        (SaveFormat::Psd(o), 2) => pick(v).and_then(|i| GREYS.get(i)).map(|c| o.grey = c.1).is_some(),
        (SaveFormat::Image(x), k) => match (&mut x.encode, k) {
            (EncodeOptions::Png(o), 1) => pick(v).and_then(|i| PNGS.get(i)).map(|c| o.compression = c.1).is_some(),
            (EncodeOptions::Png(o), 2) => b(v).map(|on| o.interlace = on).is_some(),
            (EncodeOptions::Jpeg(o), 1) => {
                n(v).filter(|x| (1.0..=100.0).contains(x)).map(|x| o.quality = x as u8).is_some()
            }
            (EncodeOptions::Jpeg(o), 2) => {
                pick(v).and_then(|i| SUBSAMPLINGS.get(i)).map(|c| o.subsampling = c.1).is_some()
            }
            (EncodeOptions::Jpeg(o), 3) => b(v).map(|on| o.progressive = on).is_some(),
            (EncodeOptions::WebP(o), 1) => match b(v) {
                Some(true) => (o.lossy = None, true).1,
                Some(false) => {
                    if o.lossy.is_none() {
                        o.lossy = Some(webp::LossyOptions::default());
                    }
                    true
                }
                None => false,
            },
            (EncodeOptions::WebP(o), 2) => match (o.lossy.as_mut(), n(v)) {
                (Some(l), Some(q)) if (0.0..=100.0).contains(&q) => (l.quality = q, true).1,
                _ => false,
            },
            (EncodeOptions::WebP(o), 3) => {
                let e = n(v);
                match o.lossy.as_mut() {
                    Some(l) => e.filter(|x| (0.0..=6.0).contains(x)).map(|x| l.effort = x as u8).is_some(),
                    None => e.filter(|x| (0.0..=9.0).contains(x)).map(|x| o.effort = x as u8).is_some(),
                }
            }
            (EncodeOptions::Tiff(o), 1) => pick(v).and_then(|i| TIFFS.get(i)).map(|c| o.compression = c.1).is_some(),
            (EncodeOptions::Gif(o), 1) => {
                n(v).filter(|x| (2.0..=256.0).contains(x)).map(|x| o.quantize.colors = x as u16).is_some()
            }
            (EncodeOptions::Gif(o), 2) => match pick(v) {
                Some(0) => (o.quantize.dither = Dither::None, true).1,
                Some(1) => {
                    o.quantize.dither =
                        Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: false };
                    true
                }
                Some(2) => (o.quantize.dither = Dither::Ordered { size: 8, amount: None }, true).1,
                _ => false,
            },
            _ => false,
        },
        _ => false,
    }
}

/// The options dialog's inspector: a copy of the format edited in place.
pub(crate) struct OptionProps(pub Arc<Mutex<SaveFormat>>);

impl PropertySource for OptionProps {
    fn count(&self) -> usize {
        props(&self.0.lock().unwrap_or_else(|p| p.into_inner())).len()
    }

    fn property(&self, index: usize, out: &mut Property) {
        if let Some(p) = props(&self.0.lock().unwrap_or_else(|p| p.into_inner())).into_iter().nth(index) {
            *out = p;
        }
    }

    fn set(&mut self, key: u64, value: &PropValue) -> bool {
        set(&mut self.0.lock().unwrap_or_else(|p| p.into_inner()), key, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_pick_formats_or_get_extensions() {
        let all = SaveFormat::all();
        let png = all.iter().position(|f| f.name() == "PNG").unwrap();
        let jpeg = all.iter().position(|f| f.name() == "JPEG").unwrap();
        assert_eq!(resolve_name("photo", &all, png), ("photo.png".into(), png));
        assert_eq!(resolve_name("photo.JPEG", &all, png), ("photo.JPEG".into(), jpeg));
        assert_eq!(resolve_name("photo.v2", &all, png), ("photo.v2.png".into(), png));
        assert_eq!(resolve_name("photo.", &all, png), ("photo.png".into(), png));
        assert_eq!(resolve_name(".hidden", &all, png), (".hidden.png".into(), png));
        assert_eq!(resolve_name("a.ora", &all, png).1, 1);
        assert_eq!(rename_for("photo.png", &all[png], &all[jpeg]), "photo.jpg");
        assert_eq!(rename_for("photo.txt", &all[png], &all[jpeg]), "photo.txt");
        assert_eq!(bad_name("  "), Some("Type a name to save as."));
        assert_eq!(bad_name(".."), Some("That name cannot be used."));
        assert_eq!(bad_name("ok.png"), None);
    }

    #[test]
    fn an_offered_extension_goes_when_a_whole_name_is_typed_before_it() {
        let all = SaveFormat::all();
        let after = |offered: &str, changes: &[(&str, usize)]| {
            let mut o = OfferedExt::put(offered, &all);
            for &(text, caret) in changes {
                o.changed(text, caret);
            }
            o.name(changes.last().map_or(offered, |c| c.0), &all).to_string()
        };
        let u = "Untitled.bkimage";
        assert_eq!(after(u, &[("sun.jpg.bkimage", 7)]), "sun.jpg");
        assert_eq!(after(u, &[("s.bkimage", 1), ("sun.JPG.bkimage", 7)]), "sun.JPG");
        assert_eq!(after(u, &[("sun.bkimage.bkimage", 11)]), "sun.bkimage");
        // no format's extension: kept
        assert_eq!(after(u, &[("sun.v2.bkimage", 6)]), "sun.v2.bkimage");
        assert_eq!(after(u, &[(".jpg.bkimage", 4)]), ".jpg.bkimage");
        // the whole name typed or pasted, the extension touched, or put back by hand: the user's own
        assert_eq!(after(u, &[("s", 1), ("sun.jpg.bkimage", 15)]), "sun.jpg.bkimage");
        assert_eq!(after(u, &[("sun.jpg.bkimage", 15)]), "sun.jpg.bkimage");
        assert_eq!(after(u, &[("Untitled.bkimag", 15), (u, 16), ("sun.jpg.bkimage", 7)]), "sun.jpg.bkimage");
        // a name that had two already, one nobody typed, and a text that was put there since
        assert_eq!(after("a.png.bkimage", &[("b.png.bkimage", 1)]), "b.png.bkimage");
        assert_eq!(after("a.png.bkimage", &[]), "a.png.bkimage");
        let mut o = OfferedExt::put(u, &all);
        o.changed("sun.jpg.bkimage", 7);
        assert_eq!(o.name("moon.jpg.bkimage", &all), "moon.jpg.bkimage");
        // characters of several bytes, and nothing at all
        assert_eq!(after(u, &[("été.png.bkimage", 9)]), "été.png");
        assert_eq!(after("", &[("é", 2)]), "é");
    }

    #[test]
    fn every_option_set_back_and_read() {
        for mut f in SaveFormat::all() {
            let before = f.to_text().unwrap();
            for p in props(&f) {
                // each property's own value is taken back unchanged
                assert!(set(&mut f, p.key, &p.value) || p.read_only, "{} {}", f.name(), p.name);
            }
            assert_eq!(f.to_text().unwrap(), before, "{}", f.name());
        }
        let mut j = SaveFormat::Image(crate::imaging::doc::ExportOptions {
            encode: EncodeOptions::Jpeg(Default::default()),
            ..Default::default()
        });
        assert!(set(&mut j, 1, &PropValue::number(92.0, 1.0, 100.0, 1.0)));
        assert!(!set(&mut j, 1, &PropValue::number(0.0, 1.0, 100.0, 1.0)));
        assert!(set(&mut j, 2, &PropValue::choice(0, &["4:4:4"])));
        assert_eq!(j.to_text().unwrap(), r#"{"image": {"format": {"jpeg": {"quality": 92, "subsampling": "4:4:4"}}}}"#);
    }
}
