#![forbid(unsafe_code)]
//! TrueType/OpenType text via fontdue, with a per-size glyph cache.

use crate::surface::{Color, Surface};
use std::collections::HashMap;

pub struct Font {
    inner: fontdue::Font,
    cache: HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>,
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
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let inner = fontdue::Font::from_bytes(data, fontdue::FontSettings::default()).map_err(|e| e.to_string())?;
        Ok(Self { inner, cache: HashMap::new() })
    }

    fn glyph(&mut self, ch: char, px: f32) -> &(fontdue::Metrics, Vec<u8>) {
        let key = (ch, px.to_bits());
        if self.cache.len() > 4096 {
            self.cache.clear();
        }
        let font = &self.inner;
        self.cache.entry(key).or_insert_with(|| font.rasterize(ch, px))
    }

    fn line_metrics(&self, px: f32) -> (f32, f32) {
        match self.inner.horizontal_line_metrics(px) {
            Some(m) => (m.ascent, m.new_line_size),
            None => (px, px * 1.2),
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
                pen += self.glyph(ch, px).0.advance_width;
            }
        }
        max_w = max_w.max(pen);
        (max_w.ceil() as i32, (line_h * lines as f32).ceil() as i32)
    }

    /// Draw `text` with its top-left corner at (x, y).
    pub fn draw(&mut self, dst: &mut Surface, text: &str, x: i32, y: i32, px: f32, color: Color) {
        let px = clamp_px(px);
        let (ascent, line_h) = self.line_metrics(px);
        let (mut pen_x, mut baseline) = (x as f32, y as f32 + ascent);
        for ch in text.chars() {
            if ch == '\n' {
                pen_x = x as f32;
                baseline += line_h;
                continue;
            }
            let (m, bitmap) = {
                let g = self.glyph(ch, px);
                (g.0, g.1.clone())
            };
            let gx = (pen_x + m.xmin as f32).round() as i32;
            let gy = (baseline - m.height as f32 - m.ymin as f32).round() as i32;
            if m.width > 0 {
                for row in 0..m.height {
                    for col in 0..m.width {
                        let cov = bitmap[row * m.width + col] as u32;
                        if cov > 0 {
                            let a = (cov * color.a as u32 / 255) as u8;
                            dst.set(
                                gx.saturating_add(col as i32),
                                gy.saturating_add(row as i32),
                                Color::new(color.r, color.g, color.b, a),
                            );
                        }
                    }
                }
            }
            pen_x += m.advance_width;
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
}
