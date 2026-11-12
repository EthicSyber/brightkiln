//! Image metadata shared by the codecs: colour tags, text, density, time, EXIF and orientation.
//!
//! [`ImageMeta`] travels beside a [`Raster`](super::Raster) rather than on it, so operations never carry stale tags.
//! Colour tags (gamma, chromaticities, ICC profiles) are kept but not applied: colour management comes later.

/// How an image is meant to be turned for display, as EXIF orientation values 1 to 8 describe it.
///
/// ```
/// use brightkiln::imaging::Orientation;
///
/// let o = Orientation::from_exif(6).unwrap();
/// assert_eq!(o, Orientation::Rotate90);
/// assert_eq!(o.exif(), 6);
/// assert!(o.swaps_size());
/// assert_eq!(Orientation::from_exif(9), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Orientation {
    /// 1: shown as stored.
    #[default]
    Normal,
    /// 2: mirrored left to right.
    MirrorHorizontal,
    /// 3: turned half a turn.
    Rotate180,
    /// 4: mirrored top to bottom.
    MirrorVertical,
    /// 5: mirrored about the top-left to bottom-right diagonal.
    Transpose,
    /// 6: turned a quarter turn clockwise for display.
    Rotate90,
    /// 7: mirrored about the top-right to bottom-left diagonal.
    Transverse,
    /// 8: turned a quarter turn anticlockwise for display.
    Rotate270,
}

const ORIENTATIONS: [Orientation; 8] = [
    Orientation::Normal,
    Orientation::MirrorHorizontal,
    Orientation::Rotate180,
    Orientation::MirrorVertical,
    Orientation::Transpose,
    Orientation::Rotate90,
    Orientation::Transverse,
    Orientation::Rotate270,
];

impl Orientation {
    /// The orientation for an EXIF value (1 to 8), or `None` for any other value.
    pub fn from_exif(v: u16) -> Option<Orientation> {
        ORIENTATIONS.get((v as usize).wrapping_sub(1)).copied()
    }

    /// The EXIF value (1 to 8).
    pub fn exif(self) -> u16 {
        ORIENTATIONS.iter().position(|&o| o == self).unwrap_or(0) as u16 + 1
    }

    /// Whether turning the image for display swaps its width and height (values 5 to 8).
    pub fn swaps_size(self) -> bool {
        self.exif() >= 5
    }
}

/// How colours are meant to be mapped when they can't all be shown (the sRGB chunk's rendering intent).
///
/// ```
/// use brightkiln::imaging::RenderingIntent;
/// assert_ne!(RenderingIntent::Perceptual, RenderingIntent::Saturation);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RenderingIntent {
    /// 0: for photographs.
    Perceptual,
    /// 1: keeps colours that fit as they are.
    RelativeColorimetric,
    /// 2: for charts and graphics.
    Saturation,
    /// 3: keeps colours exactly, white point included.
    AbsoluteColorimetric,
}

/// The CIE x, y chromaticities of the white point and the three primaries, each times 100 000.
///
/// ```
/// use brightkiln::imaging::Chromaticities;
/// let c = Chromaticities { white: [31270, 32900], red: [64000, 33000], green: [30000, 60000], blue: [15000, 6000] };
/// assert_eq!(c.white[0], 31270);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chromaticities {
    /// White point x, y.
    pub white: [u32; 2],
    /// Red x, y.
    pub red: [u32; 2],
    /// Green x, y.
    pub green: [u32; 2],
    /// Blue x, y.
    pub blue: [u32; 2],
}

/// An embedded ICC colour profile, kept as bytes (decompressed).
///
/// ```
/// use brightkiln::imaging::IccProfile;
/// let p = IccProfile { name: "display".into(), data: vec![0; 128] };
/// assert_eq!(p.data.len(), 128);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IccProfile {
    /// The profile's name as the file gives it.
    pub name: String,
    /// The profile itself.
    pub data: Vec<u8>,
}

/// How a text entry is stored in a file.
///
/// ```
/// use brightkiln::imaging::{TextEntry, TextKind};
/// assert_eq!(TextEntry::new("Title", "Kiln").kind, TextKind::Latin1);
/// assert_eq!(TextEntry::new("Title", "Kiln ←").kind, TextKind::Utf8);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextKind {
    /// Latin-1 text (PNG tEXt and zTXt).
    Latin1,
    /// UTF-8 text with an optional language and translated key (PNG iTXt).
    Utf8,
}

/// One text entry (a key and its value), such as "Title", "Author", "Description" or "Software".
///
/// ```
/// use brightkiln::imaging::TextEntry;
/// let t = TextEntry::new("Author", "me");
/// assert_eq!((t.key.as_str(), t.value.as_str(), t.compressed), ("Author", "me", false));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextEntry {
    /// The key (1 to 79 Latin-1 characters in PNG).
    pub key: String,
    /// The text.
    pub value: String,
    /// The language tag (UTF-8 entries only), such as "en" or "fr-CA"; empty when unknown.
    pub language: String,
    /// The key translated into that language (UTF-8 entries only); empty when none.
    pub translated_key: String,
    /// How the entry is stored.
    pub kind: TextKind,
    /// Whether the value is stored compressed.
    pub compressed: bool,
}

impl TextEntry {
    /// An uncompressed entry, Latin-1 when every character fits and UTF-8 otherwise.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> TextEntry {
        let (key, value) = (key.into(), value.into());
        let latin = value.chars().all(|c| (c as u32) < 256);
        let kind = if latin { TextKind::Latin1 } else { TextKind::Utf8 };
        TextEntry { key, value, language: String::new(), translated_key: String::new(), kind, compressed: false }
    }
}

/// The unit of a [`Density`].
///
/// ```
/// use brightkiln::imaging::DensityUnit;
/// assert_ne!(DensityUnit::Meter, DensityUnit::Inch);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DensityUnit {
    /// No unit: only the aspect ratio of the pixels is known.
    Unknown,
    /// Pixels per metre.
    Meter,
    /// Pixels per inch.
    Inch,
}

/// Pixels per unit along x and y (how large the image is meant to print).
///
/// ```
/// use brightkiln::imaging::{Density, DensityUnit};
/// let d = Density { x: 11811, y: 11811, unit: DensityUnit::Meter };
/// assert_eq!(d.dpi().map(|(x, _)| x.round()), Some(300.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Density {
    /// Pixels per unit along x.
    pub x: u32,
    /// Pixels per unit along y.
    pub y: u32,
    /// The unit.
    pub unit: DensityUnit,
}

impl Density {
    /// The density in dots per inch along x and y, or `None` when the unit is unknown.
    pub fn dpi(&self) -> Option<(f64, f64)> {
        match self.unit {
            DensityUnit::Unknown => None,
            DensityUnit::Inch => Some((self.x as f64, self.y as f64)),
            DensityUnit::Meter => Some((self.x as f64 * 0.0254, self.y as f64 * 0.0254)),
        }
    }
}

/// A moment in UTC (when the image was last changed).
///
/// ```
/// use brightkiln::imaging::Timestamp;
/// let t = Timestamp { year: 2026, month: 11, day: 12, hour: 9, minute: 30, second: 0 };
/// assert_eq!(t.month, 11);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timestamp {
    /// The year, such as 2026.
    pub year: u16,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    /// 0 to 23.
    pub hour: u8,
    /// 0 to 59.
    pub minute: u8,
    /// 0 to 60 (60 for a leap second).
    pub second: u8,
}

/// A suggested background colour, in the raster's own sample scale (8-bit or 16-bit values, as the pixels).
///
/// ```
/// use brightkiln::imaging::Background;
/// assert_ne!(Background::Grey(255), Background::Index(0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Background {
    /// A palette index.
    Index(u8),
    /// A grey value.
    Grey(u16),
    /// Red, green and blue values.
    Rgb([u16; 3]),
}

/// Where an unknown PNG chunk was found, so it can be written back in the same part of the file.
///
/// ```
/// use brightkiln::imaging::ChunkPlace;
/// assert_ne!(ChunkPlace::BeforePlte, ChunkPlace::AfterIdat);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChunkPlace {
    /// Before the palette (and the image data).
    BeforePlte,
    /// After the palette, before the image data.
    BeforeIdat,
    /// After the image data.
    AfterIdat,
}

/// An ancillary PNG chunk the decoder doesn't know, kept as bytes.
///
/// ```
/// use brightkiln::imaging::{ChunkPlace, RawChunk};
/// let c = RawChunk { name: *b"prVt", data: vec![1, 2], place: ChunkPlace::AfterIdat };
/// assert!(c.safe_to_copy());
/// assert_eq!(c.name_str(), "prVt");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RawChunk {
    /// The four-letter name.
    pub name: [u8; 4],
    /// The chunk's data.
    pub data: Vec<u8>,
    /// Where it was found.
    pub place: ChunkPlace,
}

impl RawChunk {
    /// Whether the chunk may be copied into a file whose pixels were changed (its fourth letter is lowercase).
    pub fn safe_to_copy(&self) -> bool {
        self.name[3] & 0x20 != 0
    }

    /// The name as text.
    pub fn name_str(&self) -> String {
        self.name.iter().map(|&c| c as char).collect()
    }
}

/// Metadata read from and written to an image file.
///
/// Every field is optional; [`ImageMeta::default`] is empty. Values are kept as the file gives them, so a file
/// read and written again keeps its tags.
///
/// ```
/// use brightkiln::imaging::{ImageMeta, TextEntry};
///
/// let mut meta = ImageMeta::default();
/// assert!(meta.is_empty());
/// meta.text.push(TextEntry::new("Title", "Kiln at dusk"));
/// assert_eq!(meta.text_value("Title"), Some("Kiln at dusk"));
/// assert!(!meta.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ImageMeta {
    /// The encoding gamma times 100 000 (45 455 for about 1/2.2; 100 000 for linear light).
    pub gamma: Option<u32>,
    /// The chromaticities of the white point and primaries.
    pub chromaticities: Option<Chromaticities>,
    /// Set when the file says it is sRGB, with its rendering intent.
    pub srgb_intent: Option<RenderingIntent>,
    /// An embedded ICC profile.
    pub icc: Option<IccProfile>,
    /// Text entries in file order.
    pub text: Vec<TextEntry>,
    /// Pixel density.
    pub density: Option<Density>,
    /// When the image was last changed.
    pub modified: Option<Timestamp>,
    /// Raw EXIF data (TIFF-structured bytes). When the orientation was applied on load, its orientation tag here
    /// has been set to 1, so writing it back does not turn the image again.
    pub exif: Option<Vec<u8>>,
    /// The EXIF orientation still to apply ([`Orientation::Normal`] once applied or when there is none).
    pub orientation: Orientation,
    /// Significant bits per channel as red, green, blue, alpha (grey repeated across the first three; alpha 0 when
    /// there is none).
    pub significant_bits: Option<[u8; 4]>,
    /// A suggested background colour.
    pub background: Option<Background>,
    /// Unknown ancillary PNG chunks, in file order.
    pub png_chunks: Vec<RawChunk>,
    /// Unknown JPEG application segments (APP0 to APP15), in file order.
    pub jpeg_segments: Vec<RawSegment>,
}

/// A JPEG application segment kept as it is: its marker (0xE0 to 0xEF for APP0 to APP15) and its contents after
/// the length field.
///
/// ```
/// use brightkiln::imaging::RawSegment;
/// let s = RawSegment { marker: 0xE3, data: b"Meta\0".to_vec() };
/// assert_eq!(s.app_number(), Some(3));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RawSegment {
    /// The marker's second byte.
    pub marker: u8,
    /// The contents.
    pub data: Vec<u8>,
}

impl RawSegment {
    /// The application segment's number (0 to 15), or `None` when the marker is not an APPn marker.
    pub fn app_number(&self) -> Option<u8> {
        (0xE0..=0xEF).contains(&self.marker).then(|| self.marker - 0xE0)
    }
}

impl ImageMeta {
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == ImageMeta::default()
    }

    /// The value of the first text entry with this key.
    pub fn text_value(&self, key: &str) -> Option<&str> {
        self.text.iter().find(|t| t.key == key).map(|t| t.value.as_str())
    }
}

/// Finds the orientation tag in IFD0 of EXIF data (with or without the "Exif\0\0" prefix): the orientation and the
/// byte position of its value and whether the data is big-endian.
pub(crate) fn exif_orientation(b: &[u8]) -> Option<(Orientation, usize, bool)> {
    let base = if b.starts_with(b"Exif\0\0") { 6 } else { 0 };
    let t = b.get(base..)?;
    let big = match t.get(0..4)? {
        [b'I', b'I', 42, 0] => false,
        [b'M', b'M', 0, 42] => true,
        _ => return None,
    };
    let r16 = |o: usize| -> Option<u16> {
        let s = t.get(o..o.checked_add(2)?)?;
        Some(if big { u16::from_be_bytes([s[0], s[1]]) } else { u16::from_le_bytes([s[0], s[1]]) })
    };
    let r32 = |o: usize| -> Option<u32> {
        let s = t.get(o..o.checked_add(4)?)?;
        let a = [s[0], s[1], s[2], s[3]];
        Some(if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) })
    };
    let ifd = r32(4)? as usize;
    let n = r16(ifd)? as usize;
    for i in 0..n {
        let e = ifd.checked_add(2 + 12 * i)?;
        if r16(e)? == 0x0112 {
            if r16(e + 2)? != 3 || r32(e + 4)? != 1 {
                return None;
            }
            return Some((Orientation::from_exif(r16(e + 8)?)?, base + e + 8, big));
        }
    }
    None
}

/// Sets the orientation tag found by [`exif_orientation`] to `o`.
pub(crate) fn exif_set_orientation(b: &mut [u8], pos: usize, big: bool, o: Orientation) {
    let v = if big { o.exif().to_be_bytes() } else { o.exif().to_le_bytes() };
    b[pos..pos + 2].copy_from_slice(&v);
}
