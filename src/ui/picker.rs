//! The colour picker: an HSV square and a hue strip, an alpha strip, old and new swatches, preset and recent colours,
//! and R, G, B, A, H, S, V and hex fields, holding exact 8- or 16-bit codes.
//!
//! A picker is a node (`Content::ColorPicker`) laid out as a column of widgets it makes itself: a row with the square
//! and the two strips (image widgets showing images the UI owns, redrawn at their physical size), a row of swatches
//! (old, new, presets), a row of recent colours and a grid of labelled text inputs. Users cannot add to it or remove
//! its parts. The colour is held as codes at the picker's depth (`bits`: 8 or 16), with the HSV it came from kept as
//! well (so the hue and saturation of a grey or black survive); codes change only from codes (RGB fields, hex,
//! swatches, code) or by rounding a changed HSV, so setting a colour and reading it back is exact.

use super::{check, Color, Content, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use crate::keys::{BK_K_DOWN, BK_K_LEFT, BK_K_RIGHT, BK_K_UP};
use crate::surface::{Rect, Surface};
use std::sync::Arc;

/// The side of the HSV square, in logical pixels.
const SQUARE: f32 = 160.0;
/// The width of the hue and alpha strips, in logical pixels.
const STRIP: f32 = 16.0;
/// The side of a swatch, in logical pixels.
const SWATCH: f32 = 18.0;
/// The checkerboard under alpha, in logical pixels per square.
const CHECKER: f32 = 6.0;
/// A picker's smallest width (logical pixels): room for 16-bit values in its fields.
const MIN_WIDTH: f32 = 250.0;
/// The most preset and recent colours kept.
pub(super) const MAX_SWATCHES: usize = 16;

/// The parts of a colour picker ([`Ui::color_picker_part`]): the widgets it is made of, for focusing, styling and
/// tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PickerPart {
    /// The saturation (left to right) and value (bottom to top) square at the current hue.
    Square,
    /// The hue strip (red at the top, through yellow, green, cyan, blue and magenta, to red).
    Hue,
    /// The alpha strip (opaque at the top).
    Alpha,
    /// The colour it had when last set from code (a click there goes back to it).
    Old,
    /// The colour now.
    New,
    /// The red field (a code: 0 to 255, or 0 to 65535 at 16 bits).
    Red,
    /// The green field.
    Green,
    /// The blue field.
    Blue,
    /// The alpha field.
    Opacity,
    /// The hue field (degrees, 0 to 360).
    HueField,
    /// The saturation field (percent).
    Saturation,
    /// The value field (percent).
    Value,
    /// The hex field (`#rrggbb[aa]`, or `#rrrrggggbbbb[aaaa]` at 16 bits).
    Hex,
}

/// The fields, in the order kept in `PickerState::fields`.
const FIELDS: [PickerPart; 8] = [
    PickerPart::Red,
    PickerPart::Green,
    PickerPart::Blue,
    PickerPart::Opacity,
    PickerPart::HueField,
    PickerPart::Saturation,
    PickerPart::Value,
    PickerPart::Hex,
];

/// A picker's own state (its node's content).
#[derive(Clone, Debug)]
pub(super) struct PickerState {
    pub bits: u8,
    pub rgba: [u16; 4],
    pub hsv: [f64; 3],
    pub old: [u16; 4],
    pub square: WidgetId,
    pub hue: WidgetId,
    pub alpha: WidgetId,
    pub old_sw: WidgetId,
    pub new_sw: WidgetId,
    pub preset_row: WidgetId,
    pub recent_row: WidgetId,
    /// Preset swatches: widget and colour (16-bit codes).
    pub presets: Vec<(WidgetId, [u16; 4])>,
    /// Recent swatches as shown: widget and colour (16-bit codes), and the generation of the list they show.
    pub recent: Vec<(WidgetId, [u16; 4])>,
    pub recent_gen: u64,
    pub fields: [WidgetId; 8],
    /// What each image was last drawn for (image widget, key), so it is redrawn only when that changes.
    pub painted: Vec<(WidgetId, [u64; 3])>,
    /// The map its images are shown through (0.34).
    pub display: Option<Shown>,
}

/// Maps 8-bit straight RGBA pixels the way a screen should show them: what a colour picker's images go through
/// ([`Ui::set_color_picker_display`]). brightkiln's colour transforms
/// ([`imaging::color::Transform`](crate::imaging::color::Transform)) are one; any other mapping can be given.
pub trait ColorMap: Send + Sync {
    /// Maps the pixels in place (red, green, blue, alpha; alpha should be kept).
    fn map_rgba8(&self, px: &mut [u8]);
    /// Names the mapping: images drawn through an equal key are not drawn again.
    fn key(&self) -> u64;
}

/// A display map held by a picker.
#[derive(Clone)]
pub(super) struct Shown(pub Arc<dyn ColorMap>);

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ColorMap({:x})", self.0.key())
    }
}

/// The largest code at a depth.
fn top(bits: u8) -> u32 {
    if bits == 16 {
        65535
    } else {
        255
    }
}

/// Codes from one depth to another (16 to 8 rounds to the nearest; 8 to 16 is exact).
pub(super) fn convert(c: [u16; 4], from: u8, to: u8) -> [u16; 4] {
    match (from, to) {
        (8, 16) => c.map(|v| v.wrapping_mul(257)),
        (16, 8) => c.map(|v| ((v as u32 * 255 + 32767) / 65535) as u16),
        _ => c,
    }
}

/// HSV (hue in degrees, saturation and value from 0 to 1) to RGB from 0 to 1.
pub(super) fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [f64; 3] {
    let h = (h.rem_euclid(360.0)) / 60.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as i32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// RGB codes to HSV, keeping `old`'s hue where there is none (a grey) and its saturation where there is none (black).
pub(super) fn codes_to_hsv(c: [u16; 4], bits: u8, old: [f64; 3]) -> [f64; 3] {
    let m = top(bits) as f64;
    let [r, g, b] = [c[0], c[1], c[2]].map(|v| v as f64 / m);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let v = max;
    let s = if max > 0.0 { d / max } else { old[1] };
    let h = if d > 0.0 {
        let h = if max == r {
            60.0 * ((g - b) / d)
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        h.rem_euclid(360.0)
    } else {
        old[0]
    };
    [h, s, v]
}

/// HSV to codes at a depth (alpha kept from `alpha`).
pub(super) fn hsv_to_codes(hsv: [f64; 3], bits: u8, alpha: u16) -> [u16; 4] {
    let m = top(bits) as f64;
    let rgb = hsv_to_rgb(hsv[0], hsv[1].clamp(0.0, 1.0), hsv[2].clamp(0.0, 1.0));
    let c = |x: f64| (x * m).round().clamp(0.0, m) as u16;
    [c(rgb[0]), c(rgb[1]), c(rgb[2]), alpha]
}

/// The decimals HSV fields show at a depth: enough that typing back what is shown gives the same codes.
fn decimals(bits: u8) -> usize {
    if bits == 16 {
        4
    } else {
        2
    }
}

/// Codes as hex: two digits each at 8 bits, four at 16; alpha left out when opaque.
pub(super) fn hex_text(c: [u16; 4], bits: u8) -> String {
    let n = if bits == 16 { 4 } else { 2 };
    let k = if c[3] as u32 == top(bits) { 3 } else { 4 };
    let mut s = String::from("#");
    for v in &c[..k] {
        s += &format!("{v:0n$x}");
    }
    s
}

/// Reads colour text: `#rrggbb`, `#rrggbbaa` (8-bit digits), `#rrrrggggbbbb` or `#rrrrggggbbbbaaaa` (16-bit digits),
/// the `#` optional, either case, spaces around ignored; the codes come out at depth `bits` (8 or 16): 8-bit digits
/// scale up exactly, 16-bit ones round to the nearest 8-bit code. Alpha left out is opaque.
///
/// ```
/// use brightkiln::ui::parse_color_text;
/// assert_eq!(parse_color_text("#ff8000", 8), Ok([255, 128, 0, 255]));
/// assert_eq!(parse_color_text("FF800080", 16), Ok([65535, 32896, 0, 32896]));
/// assert_eq!(parse_color_text(" #ffff80000000 ", 8), Ok([255, 128, 0, 255]));
/// assert!(parse_color_text("#ff80", 8).is_err());
/// ```
pub fn parse_color_text(text: &str, bits: u8) -> Result<[u16; 4], UiError> {
    check(bits == 8 || bits == 16, "a depth of 8 or 16 bits")?;
    let t = text.trim();
    let t = t.strip_prefix('#').unwrap_or(t);
    let bad = UiError::InvalidValue("colour text is #rrggbb, #rrggbbaa, #rrrrggggbbbb or #rrrrggggbbbbaaaa");
    if !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad);
    }
    let (n, from) = match t.len() {
        6 | 8 => (2, 8u8),
        12 | 16 => (4, 16u8),
        _ => return Err(bad),
    };
    let mut c = [0u16; 4];
    c[3] = top(from) as u16;
    for (i, slot) in c.iter_mut().enumerate().take(t.len() / n) {
        *slot = u16::from_str_radix(&t[i * n..i * n + n], 16).map_err(|_| bad.clone())?;
    }
    Ok(convert(c, from, bits))
}

/// A number from a field: finite, from `lo` to `hi`, with an optional `%` or `°` after it.
fn field_number(text: &str, lo: f64, hi: f64) -> Option<f64> {
    let t = text.trim();
    let t = t.strip_suffix('%').or_else(|| t.strip_suffix('°')).unwrap_or(t).trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'+') {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    (v.is_finite() && v >= lo && v <= hi).then_some(v)
}

/// A swatch's or strip's pixels: the colours (straight 8-bit RGBA) over a checkerboard of `cell` pixels, row by row:
/// `fill(y, row)` writes row `y`'s `w` colours (4 bytes each), which go through the display map if any, then are mixed
/// over the checkerboard straight into the image's buffer (0.36 2x: one `Surface::set` a pixel made large pickers
/// slow, under a fuzzer's instrumentation most of all).
fn over_checker(
    w: u32,
    h: u32,
    cell: u32,
    mut fill: impl FnMut(u32, &mut [u8]),
    map: Option<&dyn ColorMap>,
) -> Surface {
    let (sw, sh) = (w.max(1), h.max(1));
    assert!(u64::from(sw) * u64::from(sh) <= crate::surface::BK_MAX_PIXELS, "surface too large");
    let cell = cell.max(1);
    let stride = sw as usize * 4;
    let mut px = vec![0u8; stride * sh as usize];
    let mut row = vec![0u8; w as usize * 4];
    for y in 0..h {
        fill(y, &mut row);
        if let Some(m) = map {
            m.map_rgba8(&mut row);
        }
        let out = &mut px[y as usize * stride..][..row.len()];
        // A checker cell at a time (its background fixed), and a pixel like the last one mixed as it was.
        let span = cell as usize * 4;
        let mut light = (y / cell).is_multiple_of(2);
        let mut last: Option<([u8; 4], bool, [u8; 4])> = None;
        for (oc, rc) in out.chunks_mut(span).zip(row.chunks(span)) {
            let bg: u32 = if light { 255 } else { 204 };
            for (o, p) in oc.chunks_exact_mut(4).zip(rc.chunks_exact(4)) {
                let p = [p[0], p[1], p[2], p[3]];
                let m = match last {
                    Some((q, l, m)) if q == p && l == light => m,
                    _ => {
                        let a = u32::from(p[3]);
                        let mix = |c: u8| ((u32::from(c) * a + bg * (255 - a) + 127) / 255) as u8;
                        let m = [mix(p[0]), mix(p[1]), mix(p[2]), 255];
                        last = Some((p, light, m));
                        m
                    }
                };
                o.copy_from_slice(&m);
            }
            light = !light;
        }
    }
    Surface::from_rgba(sw, sh, px).expect("surface too large")
}

/// Fill `row` with one colour.
fn fill_row(row: &mut [u8], c: [u8; 4]) {
    for p in row.chunks_exact_mut(4) {
        p.copy_from_slice(&c);
    }
}

/// 8-bit straight RGBA of codes at a depth.
fn to8(c: [u16; 4], bits: u8) -> [u8; 4] {
    convert(c, bits, 8).map(|v| v as u8)
}

impl Ui {
    fn picker(&self, id: WidgetId) -> Result<&PickerState, UiError> {
        match &self.node(id)?.content {
            Content::ColorPicker(p) => Ok(p),
            _ => Err(UiError::WrongKind),
        }
    }

    fn picker_mut(&mut self, id: WidgetId) -> Result<&mut PickerState, UiError> {
        match &mut self.node_mut(id)?.content {
            Content::ColorPicker(p) => Ok(p),
            _ => Err(UiError::WrongKind),
        }
    }

    /// A child of `parent` made for a picker (users cannot add these: `add` refuses picker parts).
    pub(super) fn picker_attach(&mut self, parent: WidgetId, content: Content) -> Result<WidgetId, UiError> {
        let id = self.new_node(parent, content)?;
        self.node_mut(parent)?.children.push(id);
        Ok(id)
    }

    fn picker_image(&mut self, picker: WidgetId, parent: WidgetId, w: f32, h: f32) -> Result<WidgetId, UiError> {
        let img = self.own_image(picker, Surface::new(1, 1))?;
        let id = self.picker_attach(parent, Content::Image(img, crate::sprite::WHITE))?;
        self.node_mut(id)?.props.size = [Size::Fixed(w), Size::Fixed(h)];
        Ok(id)
    }

    /// Add a colour picker as the last child of `parent`: an HSV square, a hue strip and an alpha strip, the old and
    /// new colours, preset and recent swatches, and R, G, B, A, H, S, V and hex fields. It holds `rgba` as codes at
    /// `bits` (8 or 16: a document's depth) exactly. What the user changes queues [`UiEventKind::Changed`] on the
    /// picker (read [`Ui::color_picker_value`]); fields take their text on Enter or when they lose the focus, and
    /// text that does not read goes back.
    ///
    /// ```
    /// use brightkiln::actions::Mods;
    /// use brightkiln::keys::BK_K_RETURN;
    /// use brightkiln::ui::{PickerPart, Ui, UiEventKind};
    /// let mut ui = Ui::new(640, 480);
    /// let picker = ui.add_color_picker(ui.root(), [65535, 32768, 0, 65535], 16).unwrap();
    /// let hex = ui.color_picker_part(picker, PickerPart::Hex).unwrap();
    /// assert_eq!(ui.text(hex), Some("#ffff80000000"));
    /// ui.focus(hex).unwrap();
    /// ui.set_text(hex, "#2060a0").unwrap(); // 8-bit digits scale up exactly
    /// ui.key(BK_K_RETURN, true, Mods::NONE);
    /// assert_eq!(ui.color_picker_value(picker), Some([0x2020, 0x6060, 0xa0a0, 65535]));
    /// assert_eq!(ui.poll().map(|e| (e.widget, e.kind)), Some((picker, UiEventKind::Changed)));
    /// assert_eq!(ui.color_picker_f32(picker).unwrap()[3], 1.0);
    /// ```
    pub fn add_color_picker(&mut self, parent: WidgetId, rgba: [u16; 4], bits: u8) -> Result<WidgetId, UiError> {
        check(bits == 8 || bits == 16, "a depth of 8 or 16 bits")?;
        check(rgba.iter().all(|&v| v as u32 <= top(bits)), "codes up to the depth's largest")?;
        let none = WidgetId(0);
        let state = PickerState {
            bits,
            rgba,
            hsv: codes_to_hsv(rgba, bits, [0.0, 0.0, 0.0]),
            old: rgba,
            square: none,
            hue: none,
            alpha: none,
            old_sw: none,
            new_sw: none,
            preset_row: none,
            recent_row: none,
            presets: Vec::new(),
            recent: Vec::new(),
            recent_gen: u64::MAX,
            fields: [none; 8],
            painted: Vec::new(),
            display: None,
        };
        let p = self.add(parent, Content::ColorPicker(Box::new(state)))?;
        let made = (|| {
            self.node_mut(p)?.props.gap = 8.0;
            self.node_mut(p)?.props.min[0] = MIN_WIDTH;
            let strips = self.picker_attach(p, Content::Row)?;
            self.node_mut(strips)?.props.gap = 8.0;
            let square = self.picker_image(p, strips, SQUARE, SQUARE)?;
            let hue = self.picker_image(p, strips, STRIP, SQUARE)?;
            let alpha = self.picker_image(p, strips, STRIP, SQUARE)?;
            let swatches = self.picker_attach(p, Content::Row)?;
            self.node_mut(swatches)?.props.gap = 4.0;
            let old_sw = self.picker_image(p, swatches, SWATCH * 2.0, SWATCH)?;
            let new_sw = self.picker_image(p, swatches, SWATCH * 2.0, SWATCH)?;
            let preset_row = self.picker_attach(swatches, Content::Row)?;
            self.node_mut(preset_row)?.props.gap = 2.0;
            self.node_mut(preset_row)?.props.margin.left = 8.0;
            let recent_row = self.picker_attach(p, Content::Row)?;
            self.node_mut(recent_row)?.props.gap = 2.0;
            let grid =
                self.picker_attach(p, Content::Grid(vec![Size::Fit, Size::Fill(1.0), Size::Fit, Size::Fill(1.0)]))?;
            self.node_mut(grid)?.props.gap = 4.0;
            self.node_mut(grid)?.props.align = super::Align::Center;
            let mut fields = [none; 8];
            // Rows: R H, G S, B V, A; then the hex field on a row of its own (16-bit hex is long).
            let mut field = |ui: &mut Ui, parent: WidgetId, label: &str, i: usize| -> Result<(), UiError> {
                ui.picker_attach(parent, Content::Label(label.to_string()))?;
                let editor = Box::new(super::text_edit::TextEditor::new(false, ""));
                let f = ui.picker_attach(parent, Content::Text(editor))?;
                ui.node_mut(f)?.fit_scale = 0.4;
                ui.node_mut(f)?.props.size[0] = Size::Fill(1.0);
                fields[i] = f;
                Ok(())
            };
            for (i, label) in ["R", "H", "G", "S", "B", "V", "A"].iter().enumerate() {
                field(self, grid, label, [0, 4, 1, 5, 2, 6, 3][i])?;
            }
            let hex_row = self.picker_attach(p, Content::Row)?;
            self.node_mut(hex_row)?.props.gap = 4.0;
            self.node_mut(hex_row)?.props.align = super::Align::Center;
            field(self, hex_row, "#", 7)?;
            let s = self.picker_mut(p)?;
            (s.square, s.hue, s.alpha, s.old_sw, s.new_sw) = (square, hue, alpha, old_sw, new_sw);
            (s.preset_row, s.recent_row, s.fields) = (preset_row, recent_row, fields);
            self.pickers.insert(p);
            self.picker_write_fields(p);
            Ok(())
        })();
        if let Err(e) = made {
            let _ = self.remove_raw(p);
            return Err(e);
        }
        Ok(p)
    }

    /// Shows a picker's square, strips and swatches through a display map (a colour transform from the document's
    /// profile to the monitor's, say); `None`, the default, shows the codes as they are. The colour it holds, its
    /// fields and its events stay the stored codes: only what is drawn changes (next layout). Errors: `picker` is
    /// not a colour picker.
    ///
    /// ```
    /// use brightkiln::imaging::color::{Profile, Transform};
    /// use brightkiln::ui::Ui;
    /// use std::sync::Arc;
    /// let mut ui = Ui::new(400, 400);
    /// let p = ui.add_color_picker(ui.root(), [255, 0, 0, 255], 8).unwrap();
    /// let t = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap();
    /// ui.set_color_picker_display(p, Some(Arc::new(t))).unwrap();
    /// assert_eq!(ui.color_picker_value(p), Some([255, 0, 0, 255]));
    /// ```
    pub fn set_color_picker_display(
        &mut self,
        picker: WidgetId,
        map: Option<Arc<dyn ColorMap>>,
    ) -> Result<(), UiError> {
        self.picker_mut(picker)?.display = map.map(Shown);
        Ok(())
    }

    /// Whether a picker has a display map.
    pub fn color_picker_has_display(&self, picker: WidgetId) -> bool {
        self.picker(picker).is_ok_and(|p| p.display.is_some())
    }

    /// A picker's colour: codes at its depth ([`Ui::color_picker_depth`]); `None` if `picker` is not a picker.
    pub fn color_picker_value(&self, picker: WidgetId) -> Option<[u16; 4]> {
        self.picker(picker).ok().map(|p| p.rgba)
    }

    /// A picker's depth: 8 or 16 bits.
    pub fn color_picker_depth(&self, picker: WidgetId) -> Option<u8> {
        self.picker(picker).ok().map(|p| p.bits)
    }

    /// A picker's colour as straight RGBA from 0 to 1 (code / largest code), for a document's tools (`Fill`,
    /// `Brush`): exact at both depths (`(v * 65535).round()` gives the code back).
    pub fn color_picker_f32(&self, picker: WidgetId) -> Option<[f32; 4]> {
        let p = self.picker(picker).ok()?;
        let m = top(p.bits) as f32;
        Some(p.rgba.map(|v| v as f32 / m))
    }

    /// A picker's hue (degrees), saturation and value (0 to 1) as it holds them.
    pub fn color_picker_hsv(&self, picker: WidgetId) -> Option<[f64; 3]> {
        self.picker(picker).ok().map(|p| p.hsv)
    }

    /// Set a picker's colour (codes at its depth; queues nothing). This also becomes its old colour.
    pub fn set_color_picker_value(&mut self, picker: WidgetId, rgba: [u16; 4]) -> Result<(), UiError> {
        let bits = self.picker(picker)?.bits;
        check(rgba.iter().all(|&v| v as u32 <= top(bits)), "codes up to the depth's largest")?;
        self.picker_set(picker, rgba, None, false);
        self.picker_mut(picker)?.old = rgba;
        self.draw_dirty = true;
        Ok(())
    }

    /// Set a picker's colour from straight RGBA from 0 to 1 (each rounded to the nearest code; NaN refused).
    pub fn set_color_picker_f32(&mut self, picker: WidgetId, rgba: [f32; 4]) -> Result<(), UiError> {
        let bits = self.picker(picker)?.bits;
        check(rgba.iter().all(|v| v.is_finite()), "finite values")?;
        let m = top(bits) as f64;
        self.set_color_picker_value(picker, rgba.map(|v| (v.clamp(0.0, 1.0) as f64 * m).round() as u16))
    }

    /// Change a picker's depth (8 or 16 bits): its codes convert (16 to 8 rounds to the nearest), its fields follow.
    pub fn set_color_picker_depth(&mut self, picker: WidgetId, bits: u8) -> Result<(), UiError> {
        check(bits == 8 || bits == 16, "a depth of 8 or 16 bits")?;
        let p = self.picker_mut(picker)?;
        let from = p.bits;
        p.bits = bits;
        p.rgba = convert(p.rgba, from, bits);
        p.old = convert(p.old, from, bits);
        self.picker_write_fields(picker);
        self.draw_dirty = true;
        Ok(())
    }

    /// A picker's preset swatches (8-bit colours, at most 16; a click picks one).
    pub fn set_color_picker_swatches(&mut self, picker: WidgetId, colors: &[Color]) -> Result<(), UiError> {
        check(colors.len() <= MAX_SWATCHES, "at most 16 swatches")?;
        let row = self.picker(picker)?.preset_row;
        let old: Vec<WidgetId> = self.picker(picker)?.presets.iter().map(|e| e.0).collect();
        self.picker_clear_swatches(picker, &old)?;
        let mut made = Vec::new();
        for c in colors {
            let w = self.picker_image(picker, row, SWATCH, SWATCH)?;
            made.push((w, convert([c.r, c.g, c.b, c.a].map(u16::from), 8, 16)));
        }
        self.picker_mut(picker)?.presets = made;
        self.layout_dirty = true;
        Ok(())
    }

    /// A picker's preset swatches.
    pub fn color_picker_swatches(&self, picker: WidgetId) -> Option<Vec<Color>> {
        let p = self.picker(picker).ok()?;
        Some(
            p.presets
                .iter()
                .map(|e| convert(e.1, 16, 8))
                .map(|c| Color::new(c[0] as u8, c[1] as u8, c[2] as u8, c[3] as u8))
                .collect(),
        )
    }

    fn picker_clear_swatches(&mut self, picker: WidgetId, ws: &[WidgetId]) -> Result<(), UiError> {
        for &w in ws {
            if let Ok(Content::Image(img, _)) = self.node(w).map(|n| &n.content) {
                let img = *img;
                self.drop_owned_image(img);
            }
            self.remove_raw(w)?;
        }
        let p = self.picker_mut(picker)?;
        p.painted.retain(|e| !ws.contains(&e.0));
        Ok(())
    }

    /// The widget a picker is made of for `part` (to focus or style it, and in tests).
    pub fn color_picker_part(&self, picker: WidgetId, part: PickerPart) -> Option<WidgetId> {
        let p = self.picker(picker).ok()?;
        Some(match part {
            PickerPart::Square => p.square,
            PickerPart::Hue => p.hue,
            PickerPart::Alpha => p.alpha,
            PickerPart::Old => p.old_sw,
            PickerPart::New => p.new_sw,
            f => p.fields[FIELDS.iter().position(|&x| x == f).unwrap_or(0)],
        })
    }

    /// The preset and recent swatch widgets a picker shows, in order (presets first).
    pub fn color_picker_swatch_widgets(&self, picker: WidgetId) -> Option<Vec<WidgetId>> {
        let p = self.picker(picker).ok()?;
        Some(p.presets.iter().chain(&p.recent).map(|e| e.0).collect())
    }

    // ---- recent colours

    /// The recent colours (16-bit codes, newest first, at most 16), shared by every picker of this `Ui`. A colour
    /// dialog closed with OK adds its colour.
    pub fn recent_colors(&self) -> &[[u16; 4]] {
        &self.recent_colors
    }

    /// Put a colour (16-bit codes) first in the recent colours (moved there if it is already in them; the oldest
    /// goes past 16).
    pub fn add_recent_color(&mut self, rgba: [u16; 4]) {
        self.recent_colors.retain(|c| *c != rgba);
        self.recent_colors.insert(0, rgba);
        self.recent_colors.truncate(MAX_SWATCHES);
        self.recent_gen = self.recent_gen.wrapping_add(1);
        self.layout_dirty = true;
    }

    /// Replace the recent colours (16-bit codes, newest first; at most 16).
    pub fn set_recent_colors(&mut self, colors: &[[u16; 4]]) -> Result<(), UiError> {
        check(colors.len() <= MAX_SWATCHES, "at most 16 recent colours")?;
        self.recent_colors = colors.to_vec();
        self.recent_gen = self.recent_gen.wrapping_add(1);
        self.layout_dirty = true;
        Ok(())
    }

    /// The recent colours as text, for user settings: one 16-bit hex colour per line (`#rrrrggggbbbb`, with `aaaa`
    /// after it when not opaque).
    pub fn recent_colors_text(&self) -> String {
        self.recent_colors.iter().map(|&c| hex_text(c, 16) + "\n").collect()
    }

    /// Read recent colours from text (one colour per line as [`parse_color_text`] reads them, empty lines skipped;
    /// at most 16). All or nothing: a wrong line is an error and nothing changes.
    pub fn set_recent_colors_text(&mut self, text: &str) -> Result<(), UiError> {
        let mut out = Vec::new();
        for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            out.push(parse_color_text(l, 16)?);
        }
        self.set_recent_colors(&out)
    }

    // ---- the colour dialog

    /// Open a colour dialog: a picker holding `rgba` (codes at `bits`), OK (result 1, the default) and Cancel (2,
    /// on Escape). Read the colour from [`Ui::dialog_color_picker`] when [`UiEventKind::DialogClosed`] comes; OK
    /// also adds it to the recent colours. Unlike the message and question dialogs it stays after closing (remove
    /// it, or open it again).
    pub fn color_dialog(&mut self, title: &str, rgba: [u16; 4], bits: u8) -> Result<WidgetId, UiError> {
        let d = self.add_dialog(title)?;
        let made = (|| {
            let body = self.dialog_body(d).ok_or(UiError::WrongKind)?;
            let p = self.add_color_picker(body, rgba, bits)?;
            let ok = self.add_dialog_button(d, "OK", 1)?;
            self.add_dialog_button(d, "Cancel", 2)?;
            self.set_dialog_default(d, Some(ok))?;
            self.set_dialog_cancel(d, Some(2))?;
            self.dialog_set_picker(d, p)?;
            self.open_dialog(d)
        })();
        if let Err(e) = made {
            let _ = self.remove_raw(d);
            return Err(e);
        }
        Ok(d)
    }

    // ---- changes

    /// Set the colour: codes, or (with `hsv`) the HSV they were rounded from. `user`: queue `Changed` if it changed.
    fn picker_set(&mut self, picker: WidgetId, rgba: [u16; 4], hsv: Option<[f64; 3]>, user: bool) {
        let Ok(p) = self.picker_mut(picker) else { return };
        let changed = p.rgba != rgba || hsv.is_some_and(|h| h != p.hsv);
        p.hsv = hsv.unwrap_or_else(|| codes_to_hsv(rgba, p.bits, p.hsv));
        let codes_changed = p.rgba != rgba;
        p.rgba = rgba;
        self.picker_write_fields(picker);
        self.draw_dirty = true;
        if user && (changed || codes_changed) {
            self.push_event(UiEvent { widget: picker, kind: UiEventKind::Changed });
        }
    }

    /// Show the colour in every field.
    fn picker_write_fields(&mut self, picker: WidgetId) {
        let Ok(p) = self.picker(picker) else { return };
        let (c, h, bits, fields) = (p.rgba, p.hsv, p.bits, p.fields);
        let d = decimals(bits);
        let texts = [
            c[0].to_string(),
            c[1].to_string(),
            c[2].to_string(),
            c[3].to_string(),
            format!("{:.d$}", h[0]),
            format!("{:.d$}", h[1] * 100.0),
            format!("{:.d$}", h[2] * 100.0),
            hex_text(c, bits),
        ];
        for (f, t) in fields.iter().zip(texts) {
            if self.text(*f) != Some(t.as_str()) {
                let _ = self.set_text(*f, &t);
            }
        }
    }

    /// A field's text taken (Enter, or the focus leaving it): the colour changes if it reads, else the text goes
    /// back.
    fn picker_commit(&mut self, picker: WidgetId, field: WidgetId) {
        let Ok(p) = self.picker(picker) else { return };
        let Some(i) = p.fields.iter().position(|&f| f == field) else { return };
        let (bits, rgba, hsv) = (p.bits, p.rgba, p.hsv);
        let m = top(bits) as f64;
        let text = self.text(field).unwrap_or("").to_string();
        let shown = {
            let d = decimals(bits);
            match i {
                0..=3 => rgba[i].to_string(),
                4 => format!("{:.d$}", hsv[0]),
                5 => format!("{:.d$}", hsv[1] * 100.0),
                6 => format!("{:.d$}", hsv[2] * 100.0),
                _ => hex_text(rgba, bits),
            }
        };
        if text == shown {
            return;
        }
        match i {
            0..=3 => match field_number(&text, 0.0, m).filter(|v| v.fract() == 0.0) {
                Some(v) => {
                    let mut c = rgba;
                    c[i] = v as u16;
                    if i == 3 {
                        self.picker_set(picker, c, Some(hsv), true);
                    } else {
                        self.picker_set(picker, c, None, true);
                    }
                }
                None => self.picker_write_fields(picker),
            },
            4..=6 => {
                let (hi, scale) = if i == 4 { (360.0, 1.0) } else { (100.0, 0.01) };
                match field_number(&text, 0.0, hi) {
                    Some(v) => {
                        let mut h = hsv;
                        h[i - 4] = v * scale;
                        self.picker_set(picker, hsv_to_codes(h, bits, rgba[3]), Some(h), true);
                    }
                    None => self.picker_write_fields(picker),
                }
            }
            _ => match parse_color_text(&text, bits) {
                Ok(c) => self.picker_set(picker, c, None, true),
                Err(_) => self.picker_write_fields(picker),
            },
        }
    }

    // ---- input

    /// The picker a widget is part of (any depth), if any.
    pub(super) fn picker_of(&self, w: WidgetId) -> Option<WidgetId> {
        self.up_from(w).skip(1).find(|&a| matches!(self.node(a).map(|n| &n.content), Ok(Content::ColorPicker(_))))
    }

    /// Whether a widget is one of a picker's images that take the pointer (square, strips, swatches).
    pub(super) fn picker_hit_part(&self, w: WidgetId) -> bool {
        matches!(self.node(w).map(|n| &n.content), Ok(Content::Image(..))) && self.picker_of(w).is_some()
    }

    /// Whether a widget is a picker's square or strip (they take the focus and the arrow keys).
    pub(super) fn picker_focus_part(&self, w: WidgetId) -> bool {
        self.picker_of(w).and_then(|p| self.picker(p).ok()).is_some_and(|p| [p.square, p.hue, p.alpha].contains(&w))
    }

    /// A press on (or a drag over) a picker's square or strip at a physical point.
    pub(super) fn picker_pointer(&mut self, part: WidgetId, x: i32, y: i32) {
        let Some(picker) = self.picker_of(part) else { return };
        let Ok(r) = self.node(part).map(|n| n.rect) else { return };
        let Ok(p) = self.picker(picker) else { return };
        let (bits, rgba, mut hsv) = (p.bits, p.rgba, p.hsv);
        let t = |v: i32, at: i32, len: i32| {
            if len > 1 {
                ((v - at) as f64 / (len - 1) as f64).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let (tx, ty) = (t(x, r.x, r.w), t(y, r.y, r.h));
        if part == p.square {
            hsv[1] = tx;
            hsv[2] = 1.0 - ty;
            self.picker_set(picker, hsv_to_codes(hsv, bits, rgba[3]), Some(hsv), true);
        } else if part == p.hue {
            hsv[0] = ty * 360.0;
            self.picker_set(picker, hsv_to_codes(hsv, bits, rgba[3]), Some(hsv), true);
        } else if part == p.alpha {
            let mut c = rgba;
            c[3] = ((1.0 - ty) * top(bits) as f64).round() as u16;
            self.picker_set(picker, c, Some(hsv), true);
        }
    }

    /// A click on a picker's swatch: its colour becomes the picker's.
    pub(super) fn picker_click(&mut self, part: WidgetId) {
        let Some(picker) = self.picker_of(part) else { return };
        let Ok(p) = self.picker(picker) else { return };
        let bits = p.bits;
        let c = if part == p.old_sw {
            Some(p.old)
        } else {
            p.presets.iter().chain(&p.recent).find(|e| e.0 == part).map(|e| convert(e.1, 16, bits))
        };
        if let Some(c) = c {
            self.picker_set(picker, c, None, true);
        }
    }

    /// An arrow key on a focused square or strip: 1% steps (10% with Shift); a degree on the hue (10 with Shift).
    /// Whether it was taken.
    pub(super) fn picker_key(&mut self, part: WidgetId, code: i32, shift: bool) -> bool {
        let Some(picker) = self.picker_of(part) else { return false };
        let Ok(p) = self.picker(picker) else { return false };
        let (bits, rgba, mut hsv) = (p.bits, p.rgba, p.hsv);
        let step = if shift { 0.1 } else { 0.01 };
        let (dx, dy) = match code {
            BK_K_LEFT => (-1.0, 0.0),
            BK_K_RIGHT => (1.0, 0.0),
            BK_K_UP => (0.0, -1.0),
            BK_K_DOWN => (0.0, 1.0),
            _ => return false,
        };
        if part == p.square {
            hsv[1] = (hsv[1] + dx * step).clamp(0.0, 1.0);
            hsv[2] = (hsv[2] - dy * step).clamp(0.0, 1.0);
            self.picker_set(picker, hsv_to_codes(hsv, bits, rgba[3]), Some(hsv), true);
        } else if part == p.hue {
            if dy == 0.0 {
                return false;
            }
            hsv[0] = (hsv[0] + dy * if shift { 10.0 } else { 1.0 }).clamp(0.0, 360.0);
            self.picker_set(picker, hsv_to_codes(hsv, bits, rgba[3]), Some(hsv), true);
        } else if part == p.alpha {
            if dy == 0.0 {
                return false;
            }
            let m = top(bits) as f64;
            let mut c = rgba;
            c[3] = ((c[3] as f64 / m - dy * step).clamp(0.0, 1.0) * m).round() as u16;
            self.picker_set(picker, c, Some(hsv), true);
        } else {
            return false;
        }
        true
    }

    /// An event from a picker's own widgets: a field submitted takes its text; the rest is the picker's business
    /// (it queues `Changed` itself). Whether the event was swallowed.
    pub(super) fn picker_event(&mut self, e: UiEvent) -> bool {
        let Some(picker) = self.picker_of(e.widget) else { return false };
        if e.kind == UiEventKind::Submitted {
            self.picker_commit(picker, e.widget);
        }
        true
    }

    /// The focus moved: a field that lost it takes its text.
    pub(super) fn picker_focus_check(&mut self) {
        if self.picker_focus == self.focus {
            return;
        }
        if let Some(f) = self.picker_focus.take() {
            if let Some(p) = self.picker_of(f) {
                self.picker_commit(p, f);
            }
        }
        let field = |ui: &Ui, f: WidgetId| ui.kind(f) == Some(WidgetKind::TextInput) && ui.picker_of(f).is_some();
        self.picker_focus = self.focus.filter(|&f| field(self, f));
    }

    /// Forget a removed widget (called by `remove_raw` for each).
    pub(super) fn pickers_forget(&mut self, w: WidgetId) {
        self.pickers.remove(&w);
        if self.picker_focus == Some(w) {
            self.picker_focus = None;
        }
    }

    /// Whether a widget is a picker or one of its parts (which users cannot add to or remove).
    pub(super) fn in_picker(&self, w: WidgetId) -> bool {
        self.picker_of(w).is_some()
    }

    // ---- layout and drawing

    /// Before a layout: rebuild the recent rows that show an older list.
    pub(super) fn pickers_sync(&mut self) {
        let gen = self.recent_gen;
        let pickers: Vec<WidgetId> = self.pickers.iter().copied().collect();
        for picker in pickers {
            let Ok(p) = self.picker(picker) else { continue };
            if p.recent_gen == gen {
                continue;
            }
            let (row, old) = (p.recent_row, p.recent.iter().map(|e| e.0).collect::<Vec<_>>());
            if self.picker_clear_swatches(picker, &old).is_err() {
                continue;
            }
            let colors = self.recent_colors.clone();
            let mut made = Vec::new();
            for c in colors {
                match self.picker_image(picker, row, SWATCH, SWATCH) {
                    Ok(w) => made.push((w, c)),
                    Err(_) => break,
                }
            }
            if let Ok(p) = self.picker_mut(picker) {
                p.recent = made;
                p.recent_gen = gen;
            }
            self.layout_dirty = true;
        }
    }

    /// After a layout: draw the images whose size, scale or colours changed.
    pub(super) fn pickers_paint(&mut self) {
        let pickers: Vec<WidgetId> = self.pickers.iter().copied().collect();
        for picker in pickers {
            let Ok(p) = self.picker(picker) else { continue };
            let (bits, rgba, hsv, old, display) = (p.bits, p.rgba, p.hsv, p.old, p.display.clone());
            let mut jobs: Vec<(WidgetId, u8, [u16; 4])> = vec![
                (p.square, 0, [0; 4]),
                (p.hue, 1, [0; 4]),
                (p.alpha, 2, convert(rgba, bits, 16)),
                (p.old_sw, 3, convert(old, bits, 16)),
                (p.new_sw, 3, convert(rgba, bits, 16)),
            ];
            jobs.extend(p.presets.iter().chain(&p.recent).map(|e| (e.0, 3, e.1)));
            let cell = (CHECKER * self.scale).round().max(1.0) as u32;
            for (w, kind, c) in jobs {
                let Ok(n) = self.node(w) else { continue };
                let (r, img) = match n.content {
                    Content::Image(img, _) if n.shown => (n.rect, img),
                    _ => continue,
                };
                let (pw, ph) = (r.w.max(1) as u32, r.h.max(1) as u32);
                let hue_bits = if kind == 0 { hsv[0].to_bits() } else { 0 };
                let colour = u64::from(c[0]) << 48 | u64::from(c[1]) << 32 | u64::from(c[2]) << 16 | u64::from(c[3]);
                let shown = display.as_ref().map_or(0, |m| m.0.key().rotate_left(29));
                let key =
                    [u64::from(pw) << 32 | u64::from(ph), hue_bits ^ u64::from(kind), colour ^ u64::from(cell) ^ shown];
                let known = self.picker(picker).ok().and_then(|p| p.painted.iter().find(|e| e.0 == w).map(|e| e.1));
                if known == Some(key) {
                    continue;
                }
                let surface = paint(kind, pw, ph, hsv[0], c, cell, display.as_ref().map(|m| &*m.0));
                self.set_owned_image(img, surface);
                if let Ok(p) = self.picker_mut(picker) {
                    match p.painted.iter_mut().find(|e| e.0 == w) {
                        Some(e) => e.1 = key,
                        None => p.painted.push((w, key)),
                    }
                }
            }
        }
    }

    /// Markers over a picker's square and strips: a ring at the saturation and value, a bar at the hue and alpha.
    pub(super) fn picker_overlay(&self, cmds: &mut Vec<super::DrawCmd>, picker: WidgetId) {
        use super::DrawCmd;
        let Ok(p) = self.picker(picker) else { return };
        let style = self.node(picker).ok().and_then(|n| n.style).unwrap_or(self.theme.color_picker);
        let (light, dark) = (style.normal.text, Color::new(0, 0, 0, style.normal.text.a));
        let line = (self.scale.round() as i32).max(1);
        let rect = |w: WidgetId| self.node(w).ok().filter(|n| n.shown).map(|n| n.rect);
        let frame = style.normal.border;
        for w in [p.square, p.hue, p.alpha] {
            if let Some(r) = rect(w).filter(|_| frame.a > 0) {
                cmds.push(DrawCmd::RectOutline {
                    rect: Rect { x: r.x - line, y: r.y - line, w: r.w + 2 * line, h: r.h + 2 * line },
                    thickness: line,
                    color: frame,
                });
            }
        }
        let at = |t: f64, len: i32, base: i32| base + (t.clamp(0.0, 1.0) * (len - 1).max(0) as f64).round() as i32;
        if let Some(r) = rect(p.square) {
            let (cx, cy) = (at(p.hsv[1], r.w, r.x), at(1.0 - p.hsv[2], r.h, r.y));
            let k = 3 * line;
            cmds.push(DrawCmd::RectOutline {
                rect: Rect { x: cx - k - line, y: cy - k - line, w: 2 * (k + line) + 1, h: 2 * (k + line) + 1 },
                thickness: line,
                color: dark,
            });
            cmds.push(DrawCmd::RectOutline {
                rect: Rect { x: cx - k, y: cy - k, w: 2 * k + 1, h: 2 * k + 1 },
                thickness: line,
                color: light,
            });
        }
        let m = top(p.bits) as f64;
        for (w, t) in [(p.hue, p.hsv[0] / 360.0), (p.alpha, 1.0 - p.rgba[3] as f64 / m)] {
            if let Some(r) = rect(w) {
                let y = at(t, r.h, r.y);
                cmds.push(DrawCmd::Rect {
                    rect: Rect { x: r.x - line, y: y - line, w: r.w + 2 * line, h: 3 * line },
                    color: dark,
                });
                cmds.push(DrawCmd::Rect { rect: Rect { x: r.x, y, w: r.w, h: line }, color: light });
            }
        }
    }
}

/// An image of a picker: 0 the square at `hue`, 1 the hue strip, 2 the alpha strip of `c`, 3 a swatch of `c` (16-bit
/// codes), `w` x `h` physical pixels.
///
/// With a display map the colours go through it before they are put over the checkerboard (which keeps its
/// greys); opaque colours are written as they are (mixing at full alpha changes nothing).
fn paint(kind: u8, w: u32, h: u32, hue: f64, c: [u16; 4], cell: u32, map: Option<&dyn ColorMap>) -> Surface {
    let fx = |x: u32, len: u32| if len > 1 { x as f64 / (len - 1) as f64 } else { 0.0 };
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    match kind {
        // Every pixel its own colour.
        0 => over_checker(
            w,
            h,
            cell,
            |y, row| {
                let v = 1.0 - fx(y, h);
                for (x, p) in (0u32..).zip(row.chunks_exact_mut(4)) {
                    let [r, g, b] = hsv_to_rgb(hue, fx(x, w), v);
                    p.copy_from_slice(&[byte(r), byte(g), byte(b), 255]);
                }
            },
            map,
        ),
        // One colour a row.
        1 => over_checker(
            w,
            h,
            cell,
            |y, row| {
                let [r, g, b] = hsv_to_rgb(fx(y, h) * 360.0, 1.0, 1.0);
                fill_row(row, [byte(r), byte(g), byte(b), 255]);
            },
            map,
        ),
        2 => {
            let [r, g, b, _] = to8(c, 16);
            over_checker(w, h, cell, |y, row| fill_row(row, [r, g, b, byte(1.0 - fx(y, h))]), map)
        }
        _ => {
            let c8 = to8(c, 16);
            // The left half opaque, the right half over the checkerboard (so alpha shows).
            let half = (w / 2) as usize * 4;
            over_checker(
                w,
                h,
                cell,
                |_, row| {
                    fill_row(&mut row[..half], [c8[0], c8[1], c8[2], 255]);
                    fill_row(&mut row[half..], c8);
                },
                map,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 0.36 2x: the painting as it was (one `Surface::set` a pixel), which the painting by rows must match to the byte.
    /// A swatch's or strip's pixels: the colour (straight 8-bit RGBA) over a checkerboard of `cell` pixels.
    fn over_checker_ref(
        w: u32,
        h: u32,
        cell: u32,
        f: impl Fn(u32, u32) -> [u8; 4],
        map: Option<&dyn ColorMap>,
    ) -> Surface {
        let mut s = Surface::new(w.max(1), h.max(1));
        let cell = cell.max(1);
        let mut row = Vec::with_capacity(w as usize * 4);
        for y in 0..h {
            row.clear();
            row.extend((0..w).flat_map(|x| f(x, y)));
            if let Some(m) = map {
                m.map_rgba8(&mut row);
            }
            for (x, px) in (0..w).zip(row.as_chunks::<4>().0) {
                let [r, g, b, a] = *px;
                let bg: u32 = if ((x / cell) + (y / cell)).is_multiple_of(2) { 255 } else { 204 };
                let mix = |c: u8| ((c as u32 * a as u32 + bg * (255 - a as u32) + 127) / 255) as u8;
                s.set(x as i32, y as i32, Color::new(mix(r), mix(g), mix(b), 255));
            }
        }
        s
    }

    fn paint_ref(kind: u8, w: u32, h: u32, hue: f64, c: [u16; 4], cell: u32, map: Option<&dyn ColorMap>) -> Surface {
        let fx = |x: u32, len: u32| if len > 1 { x as f64 / (len - 1) as f64 } else { 0.0 };
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        match kind {
            0 => over_checker_ref(
                w,
                h,
                cell,
                |x, y| {
                    let [r, g, b] = hsv_to_rgb(hue, fx(x, w), 1.0 - fx(y, h));
                    [byte(r), byte(g), byte(b), 255]
                },
                map,
            ),
            1 => over_checker_ref(
                w,
                h,
                cell,
                |_, y| {
                    let [r, g, b] = hsv_to_rgb(fx(y, h) * 360.0, 1.0, 1.0);
                    [byte(r), byte(g), byte(b), 255]
                },
                map,
            ),
            2 => {
                let [r, g, b, _] = to8(c, 16);
                over_checker_ref(w, h, cell, |_, y| [r, g, b, byte(1.0 - fx(y, h))], map)
            }
            _ => {
                let c8 = to8(c, 16);
                // The left half opaque, the right half over the checkerboard (so alpha shows).
                over_checker_ref(w, h, cell, |x, _| if x < w / 2 { [c8[0], c8[1], c8[2], 255] } else { c8 }, map)
            }
        }
    }

    /// A display map for the tests: swaps red and blue, and darkens green by a quarter.
    struct Swap;
    impl ColorMap for Swap {
        fn map_rgba8(&self, px: &mut [u8]) {
            for p in px.chunks_exact_mut(4) {
                p.swap(0, 2);
                p[1] -= p[1] / 4;
            }
        }
        fn key(&self) -> u64 {
            7
        }
    }

    #[test]
    fn painting_by_rows_matches_painting_by_pixels() {
        let colours = [[65535, 0, 0, 65535], [1000, 40000, 65535, 30000], [0, 0, 0, 0], [65535, 65535, 65535, 1]];
        let mut n = 0;
        for (w, h) in [(0, 5), (5, 0), (1, 1), (2, 3), (17, 9), (64, 40), (101, 3), (3, 101)] {
            for cell in [0, 1, 4, 7] {
                for kind in 0..4u8 {
                    for (i, c) in colours.iter().enumerate() {
                        let hue = 37.0 * i as f64;
                        for map in [None, Some(&Swap as &dyn ColorMap)] {
                            let a = paint(kind, w, h, hue, *c, cell, map);
                            let b = paint_ref(kind, w, h, hue, *c, cell, map);
                            assert_eq!((a.width(), a.height()), (b.width(), b.height()));
                            assert!(a.as_bytes() == b.as_bytes(), "kind {kind} {w}x{h} cell {cell} colour {c:?}");
                            n += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(n, 8 * 4 * 4 * 4 * 2);
    }

    /// What the HSV fields show for codes, read back as the fields read them, then rounded to codes again.
    fn through_fields(c: [u16; 4], bits: u8) -> [u16; 4] {
        let hsv = codes_to_hsv(c, bits, [0.0; 3]);
        let d = decimals(bits);
        let h = field_number(&format!("{:.d$}", hsv[0]), 0.0, 360.0).unwrap();
        let s = field_number(&format!("{:.d$}", hsv[1] * 100.0), 0.0, 100.0).unwrap() / 100.0;
        let v = field_number(&format!("{:.d$}", hsv[2] * 100.0), 0.0, 100.0).unwrap() / 100.0;
        hsv_to_codes([h, s, v], bits, c[3])
    }

    /// A small xorshift, for seeded samples.
    fn rng(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn every_8_bit_colour_round_trips_through_the_model_hex_and_the_hsv_fields() {
        // Every colour in release builds; every third value of each channel in debug ones (the full cube is slow).
        let step = if cfg!(debug_assertions) { 3 } else { 1 };
        for r in (0..=255u16).step_by(step) {
            for g in (0..=255u16).step_by(step) {
                for b in (0..=255u16).step_by(step) {
                    let c = [r, g, b, 255];
                    assert_eq!(hsv_to_codes(codes_to_hsv(c, 8, [0.0; 3]), 8, 255), c, "model {c:?}");
                    assert_eq!(through_fields(c, 8), c, "fields {c:?}");
                }
            }
        }
        for r in 0..=255u16 {
            let c = [r, 255 - r, r / 2, r];
            assert_eq!(parse_color_text(&hex_text(c, 8), 8), Ok(c));
            assert_eq!(convert(convert(c, 8, 16), 16, 8), c, "8 to 16 and back is exact");
        }
    }

    #[test]
    fn sixteen_bit_colours_round_trip_exactly() {
        for v in 0..=65535u16 {
            for c in [[v, 0, 0, 65535], [0, v, 0, v], [0, 0, v, 0], [v, v, v, 65535], [65535, v, 32768, 1]] {
                assert_eq!(hsv_to_codes(codes_to_hsv(c, 16, [0.0; 3]), 16, c[3]), c, "model {c:?}");
                assert_eq!(through_fields(c, 16), c, "fields {c:?}");
                assert_eq!(parse_color_text(&hex_text(c, 16), 16), Ok(c));
            }
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let n = if cfg!(debug_assertions) { 50_000 } else { 1_000_000 };
        for _ in 0..n {
            let x = rng(&mut seed);
            let c = [x as u16, (x >> 16) as u16, (x >> 32) as u16, (x >> 48) as u16];
            assert_eq!(hsv_to_codes(codes_to_hsv(c, 16, [0.0; 3]), 16, c[3]), c, "model {c:?}");
            assert_eq!(through_fields(c, 16), c, "fields {c:?}");
        }
    }

    #[test]
    fn greys_and_black_keep_their_hue_and_saturation() {
        let old = [200.0, 0.4, 0.5];
        assert_eq!(codes_to_hsv([128, 128, 128, 255], 8, old)[..2], [200.0, 0.0]);
        assert_eq!(codes_to_hsv([0, 0, 0, 255], 8, old)[..2], [200.0, 0.4]);
        assert_eq!(hsv_to_rgb(360.0, 1.0, 1.0), hsv_to_rgb(0.0, 1.0, 1.0));
    }

    #[test]
    fn hex_and_fields_read_their_forms() {
        assert_eq!(hex_text([255, 128, 0, 255], 8), "#ff8000");
        assert_eq!(hex_text([255, 128, 0, 7], 8), "#ff800007");
        assert_eq!(hex_text([1, 2, 3, 65535], 16), "#000100020003");
        assert_eq!(parse_color_text("#FF8000", 16), Ok([65535, 32896, 0, 65535]));
        assert_eq!(parse_color_text("ffff800000007fff", 8), Ok([255, 128, 0, 127]));
        for bad in ["", "#", "#ff", "#ff800", "#gg8000", "#ff8000ff00", "# ff8000", "#ff 8000", "🎨"] {
            assert!(parse_color_text(bad, 8).is_err(), "{bad:?}");
        }
        assert!(parse_color_text("#ff8000", 12).is_err());
        assert_eq!(field_number(" 50% ", 0.0, 100.0), Some(50.0));
        assert_eq!(field_number("120°", 0.0, 360.0), Some(120.0));
        for bad in ["", "-1", "101", "nan", "inf", "1e400", "5x", "1,5"] {
            assert_eq!(field_number(bad, 0.0, 100.0), None, "{bad:?}");
        }
    }
}
