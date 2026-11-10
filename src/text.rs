#![forbid(unsafe_code)]
//! TrueType/OpenType text via swash (a maintained pure-Rust font scaler), with a per-size glyph cache.
//!
//! Layout (where each glyph goes) is done once, by [`Font::layout`], and shared by the software renderer
//! (`Font::draw`) and the GPU renderer (`Canvas::draw_text`), so both put every glyph at the same pixel.

use crate::surface::{Color, Surface};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;
use swash::{CacheKey, FontRef};

static NEXT_FONT_ID: AtomicU64 = AtomicU64::new(1);

/// A TrueType font that draws text onto surfaces (see [`Font::builtin`] for the built-in one).
pub struct Font {
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))] // only the GPU glyph atlas reads it
    id: u64,
    data: Vec<u8>,
    offset: u32,
    key: CacheKey,
    scaler_cache: ScaleContext,
    cache: HashMap<(char, u32), (GlyphInfo, Vec<u8>)>,
}

/// Size and placement of one rasterized glyph, relative to its pen position and the baseline.
#[derive(Clone, Copy)]
struct GlyphInfo {
    width: usize,
    height: usize,
    left: i32, // pixels from the pen position to the bitmap's left edge
    top: i32,  // pixels from the baseline up to the bitmap's top edge
    advance: f32,
}

/// One visible glyph, positioned: its bitmap's top-left pixel and size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlacedGlyph {
    pub ch: char,
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
}

const MAX_PX: f32 = 512.0;

fn clamp_px(px: f32) -> f32 {
    if px.is_finite() {
        px.clamp(1.0, MAX_PX)
    } else {
        16.0
    }
}

impl Font {
    /// Another `Font` over the same face (same id, so it shares GPU glyph atlases), with empty caches: for handing a
    /// copy of a C font handle's font to something that keeps it.
    pub(crate) fn duplicate(&self) -> Font {
        Font {
            id: self.id,
            data: self.data.clone(),
            offset: self.offset,
            key: self.key,
            scaler_cache: ScaleContext::new(),
            cache: HashMap::new(),
        }
    }

    /// Loads a font from the bytes of a TrueType file.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        // The font libraries parse untrusted bytes. A bug in them must never take the caller down, so a panic
        // while reading the file means "not a valid font".
        let (offset, key) = catch_unwind(|| Self::check(data)).map_err(|_| "not a valid font file".to_string())??;
        Ok(Self {
            id: NEXT_FONT_ID.fetch_add(1, Ordering::Relaxed),
            data: data.to_vec(),
            offset,
            key,
            scaler_cache: ScaleContext::new(),
            cache: HashMap::new(),
        })
    }

    /// brightkiln's built-in font, **bk_sans**: a monoline geometric sans covering printable ASCII, the arrows
    /// ← ↑ → ↓ and the minus sign −, made in-house with [`fontgen`](crate::fontgen) from
    /// `assets/fonts/bk_sans.glyphs` and licensed like brightkiln (MIT OR
    /// Apache-2.0). Each call loads a fresh copy with its own glyph cache.
    ///
    /// ```
    /// let mut font = brightkiln::Font::builtin();
    /// let (w, h) = font.measure("Hello", 32.0);
    /// assert!(w > 0 && h > 0);
    /// ```
    pub fn builtin() -> Self {
        Self::from_bytes(Self::builtin_bytes()).expect("the built-in font is valid (checked by the tests)")
    }

    /// The built-in font's TrueType file, as [`builtin`](Self::builtin) loads it.
    ///
    /// ```
    /// assert_eq!(&brightkiln::Font::builtin_bytes()[..4], &[0, 1, 0, 0]);
    /// ```
    pub fn builtin_bytes() -> &'static [u8] {
        include_bytes!("../assets/fonts/bk_sans.ttf")
    }

    /// Parse the font header and refuse fonts the rest of the code cannot safely use.
    fn check(data: &[u8]) -> Result<(u32, CacheKey), String> {
        let font = FontRef::from_index(data, 0).ok_or("not a valid font file")?;
        // Every font must have horizontal metrics: the OpenType specification requires `hhea` and `hmtx`.
        // This is also a safety check. swash subtracts one from the metric count in `hhea` when it looks up a
        // glyph's width, and a missing or truncated table reads as a count of 0, which overflows (a panic in
        // builds with overflow checks, which includes debug builds and the fuzzer). Real fonts always have at
        // least one metric.
        let hhea = font.table(swash::tag_from_bytes(b"hhea")).unwrap_or(&[]);
        let long_metrics = hhea.get(34..36).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
        if long_metrics == 0 || font.table(swash::tag_from_bytes(b"hmtx")).is_none() {
            return Err("not a valid font file (it has no horizontal metrics)".to_string());
        }
        Ok((font.offset, font.key))
    }

    /// Unique per loaded font; lets the GPU glyph atlas tell fonts apart.
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    fn glyph(&mut self, ch: char, px: f32) -> &(GlyphInfo, Vec<u8>) {
        let key = (ch, px.to_bits());
        if self.cache.len() > 4096 {
            self.cache.clear();
        }
        if !self.cache.contains_key(&key) {
            let entry = self.rasterize(ch, px);
            self.cache.insert(key, entry);
        }
        &self.cache[&key]
    }

    fn rasterize(&mut self, ch: char, px: f32) -> (GlyphInfo, Vec<u8>) {
        // A damaged font can make the font libraries panic while they read glyph data. That must not escape:
        // the glyph is drawn blank instead, and the scaler (whose state a panic may have left half-updated) is
        // started afresh.
        match catch_unwind(AssertUnwindSafe(|| self.rasterize_unchecked(ch, px))) {
            Ok(entry) => entry,
            Err(_) => {
                self.scaler_cache = ScaleContext::new();
                (GlyphInfo { width: 0, height: 0, left: 0, top: 0, advance: 0.0 }, Vec::new())
            }
        }
    }

    fn rasterize_unchecked(&mut self, ch: char, px: f32) -> (GlyphInfo, Vec<u8>) {
        let font = FontRef { data: &self.data, offset: self.offset, key: self.key };
        let glyph_id = font.charmap().map(ch);
        let advance = font.glyph_metrics(&[]).scale(px).advance_width(glyph_id);
        let mut scaler = self.scaler_cache.builder(font).size(px).hint(false).build();
        match Render::new(&[Source::Outline]).format(Format::Alpha).render(&mut scaler, glyph_id) {
            Some(img)
                if img.placement.width > 0
                    && img.placement.height > 0
                    && img.data.len() == img.placement.width as usize * img.placement.height as usize =>
            {
                let p = img.placement;
                let info =
                    GlyphInfo { width: p.width as usize, height: p.height as usize, left: p.left, top: p.top, advance };
                (info, img.data)
            }
            _ => (GlyphInfo { width: 0, height: 0, left: 0, top: 0, advance }, Vec::new()),
        }
    }

    /// (ascent, line height) in pixels at `px`.
    fn line_metrics(&self, px: f32) -> (f32, f32) {
        let font = FontRef { data: &self.data, offset: self.offset, key: self.key };
        match catch_unwind(AssertUnwindSafe(|| font.metrics(&[]).scale(px))) {
            Ok(m) => (m.ascent, m.ascent + m.descent + m.leading),
            Err(_) => (px * 0.8, px * 1.2), // a damaged font: sensible proportions
        }
    }

    /// Size in pixels of `text` (handles '\n').
    pub fn measure(&mut self, text: &str, px: f32) -> (i32, i32) {
        let px = clamp_px(px);
        let (_, line_h) = self.line_metrics(px);
        let (mut max_w, mut lines) = (0.0f32, 1);
        let mut pen = 0.0f32;
        for ch in text.chars() {
            if ch == '\n' {
                max_w = max_w.max(pen);
                pen = 0.0;
                lines += 1;
            } else {
                pen += self.glyph(ch, px).0.advance;
            }
        }
        max_w = max_w.max(pen);
        (max_w.ceil() as i32, (line_h * lines as f32).ceil() as i32)
    }

    /// Where every visible glyph of `text` goes when its top-left corner is at (x, y), plus the pixel
    /// size actually used (sizes are clamped). Invisible glyphs (spaces) are left out.
    pub(crate) fn layout(&mut self, text: &str, x: i32, y: i32, px: f32) -> (Vec<PlacedGlyph>, f32) {
        let px = clamp_px(px);
        let (ascent, line_h) = self.line_metrics(px);
        let (mut pen_x, mut baseline) = (x as f32, y as f32 + ascent);
        let mut out = Vec::new();
        for ch in text.chars() {
            if ch == '\n' {
                pen_x = x as f32;
                baseline += line_h;
                continue;
            }
            let m = self.glyph(ch, px).0;
            if m.width > 0 && m.height > 0 {
                out.push(PlacedGlyph {
                    ch,
                    x: (pen_x + m.left as f32).round() as i32,
                    y: (baseline - m.top as f32).round() as i32,
                    width: m.width,
                    height: m.height,
                });
            }
            pen_x += m.advance;
        }
        (out, px)
    }

    /// Coverage (0-255, row-major, `width * height`) of one glyph at an already-clamped pixel size.
    pub(crate) fn coverage(&mut self, ch: char, px: f32) -> Vec<u8> {
        self.glyph(ch, px).1.clone()
    }

    /// Draw `text` with its top-left corner at (x, y).
    pub fn draw(&mut self, dst: &mut Surface, text: &str, x: i32, y: i32, px: f32, color: Color) {
        let (glyphs, px) = self.layout(text, x, y, px);
        for g in glyphs {
            let bitmap = self.coverage(g.ch, px);
            for row in 0..g.height {
                for col in 0..g.width {
                    let cov = bitmap[row * g.width + col] as u32;
                    if cov > 0 {
                        let a = crate::sprite::mul255(cov, color.a as u32) as u8;
                        let c = Color::new(color.r, color.g, color.b, a);
                        dst.set(g.x.saturating_add(col as i32), g.y.saturating_add(row as i32), c);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_font_data_is_an_error() {
        assert!(Font::from_bytes(b"").is_err());
        assert!(Font::from_bytes(&[0u8; 64]).is_err());
    }

    #[test]
    fn fonts_get_distinct_ids() {
        let ttf = Font::builtin_bytes();
        let (a, b) = (Font::from_bytes(ttf).unwrap(), Font::from_bytes(ttf).unwrap());
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn layout_skips_spaces_and_follows_newlines() {
        let mut f = Font::builtin();
        let (g, px) = f.layout("a b\nc", 5, 7, 20.0);
        assert_eq!(px, 20.0);
        assert_eq!(g.iter().map(|g| g.ch).collect::<String>(), "abc"); // the space has no bitmap
        assert!(g[2].y > g[0].y, "the second line is lower");
        assert_eq!(f.layout("x", 0, 0, f32::NAN).1, 16.0); // bad sizes are clamped identically everywhere
    }
}
