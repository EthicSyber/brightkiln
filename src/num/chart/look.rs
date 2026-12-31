//! The colours of charts. The series' colours are in an order in which neighbours can be told apart, also by people who see colours differently.

use super::Theme;
use crate::surface::Color;

const fn hex(v: u32) -> Color {
    Color::new((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
}

const LIGHT: [u32; 8] = [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647];
const DARK: [u32; 8] = [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263];

/// From little to much, on a light background.
const RAMP: [u32; 13] = [
    0xcce3fd, 0xb6d5f8, 0x9dc8f7, 0x84b9f3, 0x6aabf1, 0x519ced, 0x338ced, 0x257de0, 0x2370cd, 0x1b64be, 0x1757ac,
    0x0f4a96, 0x0e3d7e,
];
const SIDES_LIGHT: [u32; 7] = [0x0f4a96, 0x338ced, 0x9dc8f7, 0xefefef, 0xf5b1b1, 0xe75556, 0x9b2223];
const SIDES_DARK: [u32; 7] = [0x9dc8f7, 0x338ced, 0x1c4e87, 0x383838, 0x8a3233, 0xeb6263, 0xf8bcbc];

/// The colours that are not the data's.
#[derive(Clone, Copy, Debug)]
pub(super) struct Look {
    pub background: Color,
    pub text: Color,
    pub muted: Color,
    pub grid: Color,
    pub axis: Color,
}

pub(super) fn look(theme: Theme) -> Look {
    let [background, text, muted, grid, axis] = match theme {
        Theme::Light => [0xffffff, 0x191919, 0x666666, 0xe8e8e8, 0xa0a0a0],
        Theme::Dark => [0x191919, 0xefefef, 0x9c9c9c, 0x303030, 0x6a6a6a],
    }
    .map(hex);
    Look { background, text, muted, grid, axis }
}

pub(super) fn series(i: usize, theme: Theme) -> Color {
    hex(if theme.is_dark() { DARK } else { LIGHT }[i % 8])
}

fn between(stops: &[u32], t: f64) -> Color {
    let at = t.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let i = (at as usize).min(stops.len() - 2);
    let (a, b, f) = (hex(stops[i]), hex(stops[i + 1]), at - i as f64);
    let mix = |a: u8, b: u8| (f64::from(a) * (1.0 - f) + f64::from(b) * f).round() as u8;
    Color::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), 255)
}

/// Little is close to the background.
pub(super) fn ramp(t: f64, dark: bool) -> Color {
    between(&RAMP, if dark { 1.0 - t } else { t })
}

/// Blue below the middle, red above.
pub(super) fn two_sided(t: f64, dark: bool) -> Color {
    between(if dark { &SIDES_DARK } else { &SIDES_LIGHT }, t)
}
