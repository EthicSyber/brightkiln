//! Cell widths for terminals (the rules are in the module docs of `unicode`).

use super::{graphemes, Gcb, Props};

/// How wide East Asian Ambiguous characters are (U+00B1 ±, U+2026 …, Greek and Cyrillic letters, box drawing…):
/// narrow in most terminals, wide in those set up for Chinese, Japanese or Korean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AmbiguousWidth {
    /// One cell (the default).
    #[default]
    Narrow,
    /// Two cells.
    Wide,
}

/// The cells one code point takes: 0, 1 or 2 (the rules are in [`unicode`](super#cell-widths)'s docs).
///
/// ```
/// use brightkiln::unicode::{char_width, AmbiguousWidth::{Narrow, Wide}};
/// assert_eq!(char_width('a', Narrow), 1);
/// assert_eq!(char_width('\u{301}', Narrow), 0); // combining acute
/// assert_eq!(char_width('語', Narrow), 2);
/// assert_eq!((char_width('±', Narrow), char_width('±', Wide)), (1, 2));
/// ```
pub fn char_width(c: char, ambiguous: AmbiguousWidth) -> u8 {
    match Props::of(c).width() {
        3 => match ambiguous {
            AmbiguousWidth::Narrow => 1,
            AmbiguousWidth::Wide => 2,
        },
        w => w,
    }
}

/// The cells one grapheme cluster takes: 0, 1 or 2 (the rules are in [`unicode`](super#cell-widths)'s docs).
/// Text with more than one cluster gives the first one's width; use [`str_width`] for text.
///
/// ```
/// use brightkiln::unicode::{cluster_width, AmbiguousWidth::Narrow};
/// assert_eq!(cluster_width("e\u{301}", Narrow), 1);
/// assert_eq!(cluster_width("\u{2764}", Narrow), 1); // heavy black heart, text style by default
/// assert_eq!(cluster_width("\u{2764}\u{FE0F}", Narrow), 2); // emoji style
/// assert_eq!(cluster_width("🇯🇵", Narrow), 2);
/// assert_eq!(cluster_width("\r\n", Narrow), 0);
/// ```
pub fn cluster_width(cluster: &str, ambiguous: AmbiguousWidth) -> u8 {
    let mut chars = cluster.chars();
    let Some(c0) = chars.next() else { return 0 };
    let p0 = Props::of(c0);
    if p0.is_control() {
        return 0;
    }
    let second = chars.next();
    let mut w = char_width(c0, ambiguous);
    if w == 0 {
        // Default ignorables only: nothing shows. Anything else (a mark with no base) shows on its own.
        let rest = super::graphemes(cluster).next().unwrap_or("");
        return u8::from(!rest.chars().all(|c| Props::of(c).ignorable()));
    }
    if let Some(c1) = second {
        if p0.variation() {
            match c1 {
                '\u{FE0F}' => w = 2,
                '\u{FE0E}' => w = 1,
                _ => {}
            }
        } else if p0.gcb() == Gcb::RegionalIndicator && Props::of(c1).gcb() == Gcb::RegionalIndicator {
            w = 2;
        }
    }
    w.min(2)
}

/// The cells `s` takes: the sum of its grapheme clusters' [`cluster_width`]s.
///
/// ```
/// use brightkiln::unicode::{str_width, AmbiguousWidth::Narrow};
/// assert_eq!(str_width("Hello, 世界!", Narrow), 12);
/// ```
pub fn str_width(s: &str, ambiguous: AmbiguousWidth) -> usize {
    if s.is_ascii() && super::grapheme::fast_path_on() {
        // Every ASCII character is a cluster of its own (CR LF aside, which is 0 either way).
        return s.bytes().filter(|b| (0x20..0x7F).contains(b)).count();
    }
    graphemes(s).map(|g| usize::from(cluster_width(g, ambiguous))).sum()
}
