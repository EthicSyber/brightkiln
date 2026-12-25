use super::grapheme::{next_boundary, FAST_STEPS, NO_FAST_PATH};
use super::*;
use crate::compress::{inflate, Format};

/// One of Unicode's test files, from `tests/assets/unicode/` (stored gzipped by `scripts/gen_unicode.py`).
pub(super) fn unicode_test_file(name: &str) -> String {
    let path = format!("{}/tests/assets/unicode/{name}.gz", env!("CARGO_MANIFEST_DIR"));
    let gz = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    String::from_utf8(inflate(&gz, Format::Gzip).expect("gzip")).expect("UTF-8")
}

/// A test line (`÷ 0061 × 0308 ÷`) as its text and the byte offsets marked `÷`.
pub(super) fn parse_case(line: &str) -> Option<(String, Vec<usize>)> {
    let data = line.split('#').next()?.trim();
    if data.is_empty() {
        return None;
    }
    let mut text = String::new();
    let mut breaks = Vec::new();
    for token in data.split_whitespace() {
        match token {
            "÷" => breaks.push(text.len()),
            "×" => {}
            hex => text.push(char::from_u32(u32::from_str_radix(hex, 16).expect("hex")).expect("scalar")),
        }
    }
    Some((text, breaks))
}

fn boundaries(s: &str) -> Vec<usize> {
    let mut out: Vec<usize> = grapheme_indices(s).map(|(i, _)| i).collect();
    out.push(s.len());
    out
}

/// Every check of one text against its expected boundaries (which include 0 and the end).
fn check_text(s: &str, want: &[usize], what: &str) {
    assert_eq!(boundaries(s), want, "{what}: {s:?}");
    let joined: String = graphemes(s).collect();
    assert_eq!(joined, s);
    for i in 0..=s.len() + 1 {
        assert_eq!(is_grapheme_boundary(s, i), want.contains(&i), "{what}: is_boundary {i} of {s:?}");
        let next = want.iter().copied().find(|&b| b > i).unwrap_or(s.len());
        assert_eq!(next_grapheme_boundary(s, i), next, "{what}: next after {i} of {s:?}");
        let prev = want.iter().copied().rev().find(|&b| b < i.min(s.len())).unwrap_or(0);
        assert_eq!(prev_grapheme_boundary(s, i), prev, "{what}: prev before {i} of {s:?}");
    }
}

#[test]
fn grapheme_break_test_every_case() {
    let text = unicode_test_file("GraphemeBreakTest.txt");
    assert!(text.starts_with("# GraphemeBreakTest-17.0.0.txt"));
    let mut cases = 0;
    for (n, line) in text.lines().enumerate() {
        let Some((s, want)) = parse_case(line) else { continue };
        let what = format!("GraphemeBreakTest.txt line {}", n + 1);
        check_text(&s, &want, &what);
        NO_FAST_PATH.with(|f| f.set(true));
        assert_eq!(boundaries(&s), want, "{what} without the fast path");
        NO_FAST_PATH.with(|f| f.set(false));
        cases += 1;
    }
    assert_eq!(cases, 766, "every case of the 17.0.0 file, none skipped");
}

#[test]
fn every_code_point_has_a_record() {
    let mut counts = [0u32; 30];
    for c in (0..0x11_0000u32).filter_map(char::from_u32) {
        let p = Props::of(c);
        counts[general_category(c) as usize] += 1;
        assert!(p.width() <= 3);
        let _ = (east_asian_width(c), p.gcb(), p.incb());
    }
    assert_eq!(counts[GeneralCategory::Surrogate as usize], 0);
    // UnicodeData.txt 17.0.0: 5 185 Lu? Rather than the whole census, the categories every version has many of.
    assert!(counts[GeneralCategory::OtherLetter as usize] > 100_000);
    assert_eq!(counts[GeneralCategory::Control as usize], 65);
    assert_eq!(counts[GeneralCategory::PrivateUse as usize], 6400 + 2 * 65534);
}

#[test]
fn enum_orders_match_the_generator() {
    for (i, name) in tables::GC_NAMES.iter().enumerate() {
        assert_eq!(GC_ALL[i].abbr(), *name);
        assert_eq!(GC_ALL[i] as usize, i);
    }
    let eaw = ["Neutral", "Ambiguous", "Halfwidth", "Fullwidth", "Narrow", "Wide"];
    for (i, short) in tables::EAW_NAMES.iter().enumerate() {
        assert_eq!(format!("{:?}", EAW_ALL[i]), eaw[i], "{short}");
    }
    for (i, name) in tables::GCB_NAMES.iter().enumerate() {
        assert_eq!(format!("{:?}", GCB_ALL[i]).to_lowercase(), name.replace('_', "").to_lowercase());
    }
    for (i, name) in tables::WB_NAMES.iter().enumerate() {
        assert_eq!(format!("{:?}", WB_ALL[i]).to_lowercase(), name.replace('_', "").to_lowercase());
    }
    assert_eq!(tables::SCRIPT_CODES[..3], [*b"Zzzz", *b"Zyyy", *b"Zinh"]);
    assert_eq!(version(), (17, 0, 0));
}

#[test]
fn scripts() {
    let cases = [
        ('A', "Latn", "Latin"),
        ('\u{301}', "Zinh", "Inherited"),
        (' ', "Zyyy", "Common"),
        ('λ', "Grek", "Greek"),
        ('Ж', "Cyrl", "Cyrillic"),
        ('א', "Hebr", "Hebrew"),
        ('ب', "Arab", "Arabic"),
        ('क', "Deva", "Devanagari"),
        ('中', "Hani", "Han"),
        ('あ', "Hira", "Hiragana"),
        ('ア', "Kana", "Katakana"),
        ('한', "Hang", "Hangul"),
        ('ກ', "Laoo", "Lao"),
        ('\u{378}', "Zzzz", "Unknown"),
        ('\u{10FFFF}', "Zzzz", "Unknown"),
        ('\u{0}', "Zyyy", "Common"),
    ];
    for (c, code, name) in cases {
        let s = script(c);
        assert_eq!((s.code(), s.name()), (code, name), "{c:?}");
        assert_eq!(Script::from_code(code), Some(s));
    }
    assert_eq!(script('A').opentype_tags(), [*b"latn"]);
    assert_eq!(script('あ').opentype_tags(), [*b"kana"]);
    assert_eq!(script('ກ').opentype_tags(), [*b"lao "]);
    assert_eq!(script('த').opentype_tags(), [*b"tml2", *b"taml"]);
    assert!(Script::common().opentype_tags().is_empty() && !Script::common().is_explicit());
    assert!(script('A').is_explicit());
    assert_eq!(Script::from_code("Xxxx"), None);
    assert_eq!(format!("{:?}", script('A')), "Script(Latn)");
    // Every code point's script is one the table names, and ranges are sorted.
    assert!(tables::SCRIPT_RANGES.windows(2).all(|w| w[0] >> 8 < w[1] >> 8));
    assert_eq!(tables::SCRIPT_RANGES[0] >> 8, 0);
    for r in tables::SCRIPT_RANGES {
        assert!(((r & 0xFF) as usize) < tables::SCRIPT_CODES.len());
    }
}

#[test]
fn word_break_property() {
    let cases = [
        ('a', Wb::ALetter),
        ('5', Wb::Numeric),
        (' ', Wb::WSegSpace),
        ('\'', Wb::SingleQuote),
        ('"', Wb::DoubleQuote),
        ('.', Wb::MidNumLet),
        (':', Wb::MidLetter),
        (',', Wb::MidNum),
        ('_', Wb::ExtendNumLet),
        ('ア', Wb::Katakana),
        ('א', Wb::HebrewLetter),
        ('\u{301}', Wb::Extend),
        ('\u{200D}', Wb::Zwj),
        ('\r', Wb::Cr),
        ('\n', Wb::Lf),
        ('\u{85}', Wb::Newline),
        ('\u{AD}', Wb::Format),
        ('🇫', Wb::RegionalIndicator),
        ('中', Wb::Other),
    ];
    for (c, wb) in cases {
        assert_eq!(Props::of(c).wb(), wb, "{c:?}");
    }
}

#[test]
fn properties() {
    use EastAsianWidth as E;
    use GeneralCategory as G;
    let gc = [
        ('A', G::UppercaseLetter),
        ('ß', G::LowercaseLetter),
        ('ǅ', G::TitlecaseLetter),
        ('中', G::OtherLetter),
        ('\u{301}', G::NonspacingMark),
        ('\u{93E}', G::SpacingMark),
        ('\u{20DD}', G::EnclosingMark),
        ('7', G::DecimalNumber),
        ('«', G::InitialPunctuation),
        ('»', G::FinalPunctuation),
        ('€', G::CurrencySymbol),
        ('\u{A0}', G::SpaceSeparator),
        ('\u{2028}', G::LineSeparator),
        ('\u{7F}', G::Control),
        ('\u{200D}', G::Format),
        ('\u{E000}', G::PrivateUse),
        ('\u{378}', G::Unassigned),
        ('\u{10FFFF}', G::Unassigned),
        ('\u{20000}', G::OtherLetter), // CJK Extension B (a First/Last range)
        ('\u{AC01}', G::OtherLetter),  // a Hangul syllable (a range)
    ];
    for (c, want) in gc {
        assert_eq!(general_category(c), want, "{c:?}");
    }
    assert!(G::OtherLetter.is_letter() && !G::NonspacingMark.is_letter());
    assert!(G::EnclosingMark.is_mark() && G::LetterNumber.is_number() && G::FinalPunctuation.is_punctuation());
    assert!(G::OtherSymbol.is_symbol() && G::ParagraphSeparator.is_separator() && G::Unassigned.is_other());
    assert!(!G::OtherPunctuation.is_symbol() && !G::MathSymbol.is_punctuation() && !G::Control.is_separator());
    let eaw = [
        ('a', E::Narrow),
        ('中', E::Wide),
        ('Ａ', E::Fullwidth),
        ('ｱ', E::Halfwidth),
        ('±', E::Ambiguous),
        ('é', E::Ambiguous),
        ('\u{301}', E::Ambiguous),
        ('\u{5D0}', E::Neutral),
        ('😀', E::Wide),
        ('\u{3FFFD}', E::Wide), // unassigned, in a plane EastAsianWidth.txt defaults to W
        ('\u{9FFF}', E::Wide),  // last of the CJK Unified Ideographs block
        ('\u{E0080}', E::Neutral),
    ];
    for (c, want) in eaw {
        assert_eq!(east_asian_width(c), want, "{c:?}");
    }
}

#[test]
fn widths() {
    use AmbiguousWidth::{Narrow, Wide};
    let chars = [
        ('\0', 0, 0),
        ('\u{7F}', 0, 0),
        ('\u{9B}', 0, 0),
        (' ', 1, 1),
        ('a', 1, 1),
        ('\u{AD}', 1, 1),  // soft hyphen
        ('\u{300}', 0, 0), // combining grave (also East Asian Ambiguous)
        ('\u{20DD}', 0, 0),
        ('\u{93E}', 1, 1), // Devanagari vowel sign aa (Mc)
        ('\u{200B}', 0, 0),
        ('\u{200D}', 0, 0),
        ('\u{FE0F}', 0, 0),
        ('\u{E0041}', 0, 0), // tag A
        ('\u{600}', 1, 1),   // Arabic number sign (Cf, prepended)
        ('\u{61C}', 0, 0),   // Arabic letter mark (Cf)
        ('\u{1100}', 2, 2),  // Hangul choseong
        ('\u{115F}', 2, 2),  // its filler
        ('\u{1161}', 0, 0),  // jungseong
        ('\u{11A8}', 0, 0),  // jongseong
        ('\u{AC00}', 2, 2),
        ('中', 2, 2),
        ('Ａ', 2, 2),
        ('ｱ', 1, 1),
        ('±', 1, 2),
        ('\u{E000}', 1, 2), // private use is Ambiguous
        ('😀', 2, 2),
        ('\u{2764}', 1, 1),
        ('\u{1F1EF}', 1, 1),
        ('\u{378}', 1, 1),
        ('\u{3FFFD}', 2, 2),
    ];
    for (c, narrow, wide) in chars {
        assert_eq!((char_width(c, Narrow), char_width(c, Wide)), (narrow, wide), "{c:?}");
    }
    let clusters = [
        ("", 0),
        ("\r\n", 0),
        ("\u{1}", 0),
        ("\u{200B}", 0),
        ("\u{200D}", 0),
        ("\u{FE0F}", 0),
        ("\u{301}", 1), // a mark with no base
        ("e\u{301}", 1),
        ("\u{1100}\u{1161}\u{11A8}", 2), // a syllable from jamo
        ("\u{1161}", 1),                 // a lone medial vowel shows
        ("👍🏽", 2),
        ("👨\u{200D}👩\u{200D}👧", 2),
        ("\u{2764}\u{FE0F}", 2),
        ("\u{2764}\u{FE0F}\u{200D}\u{1F525}", 2),
        ("\u{231A}\u{FE0E}", 1),  // watch, emoji by default, text style asked
        ("1\u{FE0F}\u{20E3}", 2), // keycap
        ("1\u{FE0E}", 1),
        ("a\u{FE0F}", 1), // no variation sequence for "a"
        ("🇫🇷", 2),
        ("\u{1F1EB}", 1),
        ("क्षि", 1),
        ("\u{600}1", 1),
        ("±", 1),
    ];
    for (g, want) in clusters {
        assert_eq!(cluster_width(g, Narrow), want, "{g:?}");
    }
    assert_eq!(cluster_width("±", Wide), 2);
    assert_eq!(str_width("Hello, world!\r\n\t", Narrow), 13);
    assert_eq!(str_width("e\u{301}👨\u{200D}👩\u{200D}👧🇫🇷x", Narrow), 6);
    assert_eq!(str_width("α±", Wide), 4);
}

#[test]
fn ascii_fast_paths_are_taken_and_agree() {
    let text = "The quick brown fox\r\njumps over 13 lazy dogs.\t\u{1}~";
    let before = FAST_STEPS.with(|n| n.get());
    let fast = boundaries(text);
    let width = str_width(text, AmbiguousWidth::Narrow);
    assert!(FAST_STEPS.with(|n| n.get()) > before + 40);
    NO_FAST_PATH.with(|f| f.set(true));
    let slow = boundaries(text);
    let slow_width = str_width(text, AmbiguousWidth::Narrow);
    NO_FAST_PATH.with(|f| f.set(false));
    assert_eq!(fast, slow);
    assert_eq!(width, slow_width);
    assert_eq!(width, 44);
}

/// xorshift64*, enough for test strings.
pub(super) struct TestRng(pub(super) u64);

impl TestRng {
    pub(super) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }
}

/// Code points that exercise every rule.
pub(super) const POOL: &[char] = &[
    'a',
    'Z',
    ' ',
    '1',
    '\r',
    '\n',
    '\u{1}',
    '\u{85}',
    '\u{301}',
    '\u{200D}',
    '\u{200C}',
    '\u{FE0F}',
    '\u{FE0E}',
    '\u{1F3FD}',
    '\u{1F44D}',
    '\u{1F468}',
    '\u{2764}',
    '\u{1F1EB}',
    '\u{1F1F7}',
    '\u{1100}',
    '\u{1161}',
    '\u{11A8}',
    '\u{AC00}',
    '\u{AC01}',
    '\u{915}',
    '\u{94D}',
    '\u{93C}',
    '\u{93F}',
    '\u{903}',
    '\u{600}',
    '\u{D4E}',
    '中',
    '±',
    '\u{E0041}',
    '\u{378}',
    '\u{AD}',
    '\u{1F1E6}',
];

#[test]
fn random_texts_are_consistent() {
    let mut rng = TestRng(0x9E37_79B9_7F4A_7C15);
    for round in 0..3000 {
        let len = rng.below(12);
        let s: String = (0..len).map(|_| POOL[rng.below(POOL.len())]).collect();
        let want = boundaries(&s);
        check_text(&s, &want, &format!("round {round}"));
        // Each cluster on its own is one cluster, and restarting at a boundary gives the same next boundary.
        for w in want.windows(2) {
            assert_eq!(next_boundary(&s, w[0]), w[1]);
            assert_eq!(graphemes(&s[w[0]..w[1]]).count(), 1, "{s:?}");
        }
        let total: usize = graphemes(&s).map(|g| usize::from(cluster_width(g, AmbiguousWidth::Narrow))).sum();
        assert_eq!(str_width(&s, AmbiguousWidth::Narrow), total);
        assert!(graphemes(&s).all(|g| cluster_width(g, AmbiguousWidth::Wide) <= 2));
    }
}

fn break_list(s: &str) -> Vec<usize> {
    line_breaks(s).map(|b| b.offset).collect()
}

#[test]
fn line_break_test_every_case() {
    let text = unicode_test_file("LineBreakTest.txt");
    assert!(text.starts_with("# LineBreakTest-17.0.0.txt"));
    let mut cases = 0;
    let mut failed = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let Some((s, mut want)) = parse_case(line) else { continue };
        want.retain(|&b| b != 0);
        let fast = break_list(&s);
        NO_FAST_PATH.with(|f| f.set(true));
        let slow = break_list(&s);
        NO_FAST_PATH.with(|f| f.set(false));
        if fast != want || slow != want {
            failed.push(format!("line {}: {line}\n  want {want:?} fast {fast:?} slow {slow:?}", n + 1));
        }
        cases += 1;
    }
    assert!(
        failed.is_empty(),
        "{} of {cases} cases fail:\n{}",
        failed.len(),
        failed[..failed.len().min(15)].join("\n")
    );
    assert_eq!(cases, 19338, "every case of the 17.0.0 file, none skipped");
}

#[test]
fn line_break_classes_match_the_generator() {
    for (i, name) in tables::LB_NAMES.iter().enumerate() {
        assert_eq!(format!("{:?}", line::LB_ALL[i]).to_lowercase(), name.replace('_', "").to_lowercase());
        assert_eq!(line::LB_ALL[i] as usize, i);
    }
    let lb = |c: char| Props::of(c).lb();
    use line::Lb;
    // LB1's resolution and the splits, as the generator writes them.
    assert_eq!(lb('a'), Lb::Al);
    assert_eq!(lb('\u{378}'), Lb::Al); // XX
    assert_eq!(lb('±'), Lb::Pr);
    assert_eq!(lb('§'), Lb::Al); // AI
    assert_eq!(lb('\u{E33}'), Lb::Al); // Thai sara am: SA, Lo
    assert_eq!(lb('\u{E31}'), Lb::Cm); // Thai mai han-akat: SA, Mn
    assert_eq!(lb('\u{3041}'), Lb::Ns); // small hiragana a: CJ
    assert_eq!(lb('«'), Lb::QuPi);
    assert_eq!(lb('»'), Lb::QuPf);
    assert_eq!(lb('"'), Lb::Qu);
    assert_eq!(lb('('), Lb::Op);
    assert_eq!(lb('（'), Lb::OpEa);
    assert_eq!(lb(')'), Lb::Cp);
    assert_eq!(lb('）'), Lb::Cl);
    assert_eq!(lb('\u{2010}'), Lb::Hh); // the hyphen: HH since 17.0
}

#[test]
fn pair_table_needs_context_only_where_rules_look_further() {
    let table = line::pair_table();
    let context = table.iter().map(|&v| u32::from(v & 3 == 3) + u32::from(v >> 2 == 3)).sum::<u32>();
    // Quotation marks, hyphens before letters, numbers, Aksara, flags and emoji modifiers: a small part.
    eprintln!("{context} of {} entries need context", 2 * table.len());
    assert!(context < 600, "{context} of {} entries need context", 2 * table.len());
    let before = FAST_STEPS.with(|n| n.get());
    let text = "Lorem ipsum dolor sit amet, 漢字 と かな; 1 234,5 € (x) - y.\n";
    let fast: Vec<LineBreak> = line_breaks(text).collect();
    assert!(FAST_STEPS.with(|n| n.get()) > before + 30);
    NO_FAST_PATH.with(|f| f.set(true));
    let slow: Vec<LineBreak> = line_breaks(text).collect();
    NO_FAST_PATH.with(|f| f.set(false));
    assert_eq!(fast, slow);
}

#[test]
fn line_break_kinds() {
    use BreakKind::{Allowed, Mandatory};
    let got: Vec<(usize, BreakKind)> =
        line_breaks("a b\nc\r\nd\re\u{85}f\u{2028}g\u{B}h").map(|b| (b.offset, b.kind)).collect();
    assert_eq!(
        got,
        [
            (2, Allowed),
            (4, Mandatory),
            (7, Mandatory),
            (9, Mandatory),
            (12, Mandatory),
            (16, Mandatory),
            (18, Mandatory),
            (19, Mandatory)
        ]
    );
    assert_eq!(line_breaks("").count(), 0);
    assert_eq!(break_list("\n"), [1]);
    assert_eq!(break_list("   "), [3]);
    assert_eq!(break_list("a\u{200B}b"), [4, 5]); // ZW
    assert_eq!(break_list("a\u{2060}b c"), [6, 7]); // WJ
    assert_eq!(break_list("ab"), [2]);
    assert_eq!(break_list("🇫🇷🇯🇵🇺"), [8, 16, 20]);
    assert_eq!(break_list("ภาษาไทย ok"), [22, 24]); // no breaks inside Thai
    assert_eq!(break_list("$(12.50)"), [8]);
    assert_eq!(break_list("日本語"), [3, 6, 9]);
}

/// Code points of every line break class, and a few that need context.
const LB_POOL: &[char] = &[
    'a',
    'א',
    '1',
    ' ',
    '\n',
    '\r',
    '\u{85}',
    '\u{B}',
    '\u{200B}',
    '\u{2060}',
    '\u{A0}',
    '-',
    '\u{2010}',
    '\u{AD}',
    '\u{B4}',
    '\u{2014}',
    '\u{FFFC}',
    ')',
    '）',
    ']',
    '(',
    '（',
    '!',
    '"',
    '«',
    '»',
    '「',
    '」',
    ',',
    '.',
    '/',
    '%',
    '$',
    '€',
    '\u{2024}',
    '中',
    'ぁ',
    'ー',
    '\u{301}',
    '\u{200D}',
    '\u{1F44D}',
    '\u{1F3FD}',
    '\u{1F1EB}',
    '\u{1100}',
    '\u{1161}',
    '\u{11A8}',
    '\u{AC00}',
    '\u{AC01}',
    '\u{11F00}',
    '\u{11F04}',
    '\u{11F41}',
    '\u{11F03}',
    '\u{25CC}',
    '\u{1B05}',
    '\u{1B44}',
    '\u{E31}',
    '\u{E01}',
    '\u{1FFFE}',
    '\u{1F000}',
    '\u{20DD}',
    '\u{2018}',
    '\u{2019}',
    '\u{3000}',
    '\u{2E3A}',
    '\u{1B50}',
    '\u{1BC0}',
];

#[test]
fn random_texts_break_the_same_fast_and_slow() {
    let mut rng = TestRng(0x2545_F491_4F6C_DD1D);
    for round in 0..20_000 {
        let len = 1 + rng.below(10);
        let s: String = (0..len).map(|_| LB_POOL[rng.below(LB_POOL.len())]).collect();
        let fast: Vec<LineBreak> = line_breaks(&s).collect();
        NO_FAST_PATH.with(|f| f.set(true));
        let slow: Vec<LineBreak> = line_breaks(&s).collect();
        NO_FAST_PATH.with(|f| f.set(false));
        assert_eq!(fast, slow, "round {round}: {s:?}");
        assert_eq!(fast.last().map(|b| b.offset), Some(s.len()));
        assert!(fast.windows(2).all(|w| w[0].offset < w[1].offset) && fast[0].offset > 0);
        assert!(fast.iter().all(|b| s.is_char_boundary(b.offset)));
    }
}

fn word_list(s: &str) -> Vec<usize> {
    let mut out: Vec<usize> = word_segment_indices(s).map(|(i, _)| i).collect();
    out.push(s.len());
    out
}

/// Every check of one text against its expected word boundaries (which include 0 and the end).
fn check_words(s: &str, want: &[usize], what: &str) {
    assert_eq!(word_list(s), want, "{what}: {s:?}");
    assert_eq!(word_segments(s).collect::<String>(), s);
    for i in 0..=s.len() + 1 {
        assert_eq!(is_word_boundary(s, i), want.contains(&i), "{what}: is_boundary {i} of {s:?}");
        let next = want.iter().copied().find(|&b| b > i).unwrap_or(s.len());
        assert_eq!(next_word_boundary(s, i), next, "{what}: next after {i} of {s:?}");
        let prev = want.iter().copied().rev().find(|&b| b < i.min(s.len())).unwrap_or(0);
        assert_eq!(prev_word_boundary(s, i), prev, "{what}: prev before {i} of {s:?}");
    }
}

#[test]
fn word_break_test_every_case() {
    let text = unicode_test_file("WordBreakTest.txt");
    assert!(text.starts_with("# WordBreakTest-17.0.0.txt"));
    let mut cases = 0;
    for (n, line) in text.lines().enumerate() {
        let Some((s, want)) = parse_case(line) else { continue };
        check_words(&s, &want, &format!("WordBreakTest.txt line {}", n + 1));
        cases += 1;
    }
    assert_eq!(cases, 1944, "every case of the 17.0.0 file, none skipped");
}

/// Code points for every word rule.
const WORD_POOL: &str = "aZé \u{3000}1٣\r\n\u{85}\u{B}\u{301}\u{200D}\u{AD}\u{FE0F}'\".:,;_アーא\u{1F1EB}\u{1F1F7}\u{1F44D}\u{1F3FD}\u{2764}中!$\t\u{E0041}ก";

#[test]
fn random_texts_have_consistent_words() {
    let pool: Vec<char> = WORD_POOL.chars().collect();
    let mut rng = TestRng(0x2545_F491_4F6C_DD1D);
    for round in 0..4000 {
        let len = rng.below(14);
        let s: String = (0..len).map(|_| pool[rng.below(pool.len())]).collect();
        let want = word_list(&s);
        check_words(&s, &want, &format!("round {round}"));
        // Word boundaries are grapheme boundaries, but where a cluster starts with a newline or an ignored code
        // point after one (WB3a, WB4).
        for &b in &want {
            if !is_grapheme_boundary(&s, b) {
                let before = s[..b].chars().next_back().map(|c| Props::of(c).wb());
                assert!(matches!(before, Some(Wb::Cr | Wb::Lf | Wb::Newline)), "{s:?} at {b}");
            }
        }
    }
}

#[test]
fn word_segments_by_hand() {
    fn segs(s: &str) -> Vec<&str> {
        word_segments(s).collect()
    }
    assert_eq!(segs(""), Vec::<&str>::new());
    assert_eq!(segs("foo_bar baz"), ["foo_bar", " ", "baz"]);
    assert_eq!(segs("e.g. 1,000.5"), ["e.g", ".", " ", "1,000.5"]);
    assert_eq!(segs("a\r\nb"), ["a", "\r\n", "b"]);
    assert_eq!(segs("  \t"), ["  ", "\t"]);
    assert_eq!(segs("👍🏽👨\u{200D}👩🇫🇷🇩🇪"), ["👍🏽", "👨\u{200D}👩", "🇫🇷", "🇩🇪"]);
    assert_eq!(segs("カタカナ漢字"), ["カタカナ", "漢", "字"]);
    assert_eq!(segs("א\"ב"), ["א\"ב"]);
    assert!(is_word_like("_") && !is_word_like("\u{301}"));
    // A long word: going back from its middle walks from the space before it.
    let long = format!("x {}", "a".repeat(5000));
    assert_eq!(prev_word_boundary(&long, 3000), 2);
    assert_eq!(next_word_boundary(&long, 3000), long.len());
}

/// 0.36: a window of a text's opportunities from a restart point is the whole text's, for every window of
/// strings joined from the conformance file's cases (spaces, numbers, quotes and combining marks across joins).
#[test]
fn line_breaks_in_a_window_are_the_whole_texts() {
    let text = unicode_test_file("LineBreakTest.txt");
    let cases: Vec<String> = text.lines().filter_map(parse_case).map(|(s, _)| s).collect();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut windows = 0;
    let mut restarts = 0;
    for _ in 0..600 {
        let mut s = String::new();
        for _ in 0..1 + next(12) {
            s.push_str(&cases[next(cases.len())]);
            if next(3) == 0 {
                s.push_str(["word ", "abc", " ", "12", "x\u{301}"][next(5)]);
            }
        }
        let whole: Vec<LineBreak> = line_breaks(&s).collect();
        let bounds: Vec<usize> = (0..=s.len()).filter(|&i| s.is_char_boundary(i)).collect();
        for _ in 0..8 {
            let from = bounds[next(bounds.len())];
            let to = bounds[next(bounds.len())].max(from);
            let want: Vec<LineBreak> = whole.iter().copied().filter(|b| b.offset > from && b.offset <= to).collect();
            let got: Vec<LineBreak> = line_breaks_in(&s, from, to).collect();
            assert_eq!(got, want, "{s:?} from {from} to {to}");
            restarts += usize::from(restart_before(&s, from) > 0);
            windows += 1;
        }
    }
    assert!(restarts > windows / 4, "restarts {restarts} of {windows}: the windows must start inside the text");
}

/// 0.36: an edit at or after `context_end(pos)` leaves the opportunities before `pos` as they were.
#[test]
fn context_end_bounds_what_the_rules_look_at() {
    let text = unicode_test_file("LineBreakTest.txt");
    let cases: Vec<String> = text.lines().filter_map(parse_case).map(|(s, _)| s).collect();
    let tails = ["", " ", "a", "1", "\u{301}", "(", ")", "\u{200d}", "\u{1f1e6}", "-", "\u{a0}", "\u{3000}x"];
    for (i, s) in cases.iter().enumerate().step_by(7) {
        for pos in (0..=s.len()).filter(|&p| s.is_char_boundary(p)) {
            let end = context_end(s, pos);
            if end > s.len() {
                continue;
            }
            let before: Vec<LineBreak> = line_breaks(s).filter(|b| b.offset < pos).collect();
            for t in tails.iter().chain([&cases[(i * 31 + pos) % cases.len()].as_str()]) {
                let edited = format!("{}{t}", &s[..end]);
                let after: Vec<LineBreak> = line_breaks(&edited).filter(|b| b.offset < pos).collect();
                assert_eq!(after, before, "{s:?} pos {pos} end {end} then {t:?}");
            }
        }
    }
}

/// A field of NormalizationTest.txt (`0044 0307`) as text.
fn hex_text(field: &str) -> String {
    field.split_whitespace().map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect()
}

#[test]
fn normalization_test_every_case() {
    let file = unicode_test_file("NormalizationTest.txt");
    assert!(file.starts_with("# NormalizationTest-17.0.0.txt"));
    let mut part1 = std::collections::HashSet::new();
    let (mut part, mut cases) = (0, 0);
    let (mut all, mut all_c, mut all_d) = (String::new(), String::new(), String::new());
    for (n, line) in file.lines().enumerate() {
        if let Some(p) = line.strip_prefix("@Part") {
            part = p[..1].parse().unwrap();
            continue;
        }
        let body = line.split('#').next().unwrap();
        let f: Vec<String> = body.split(';').take(5).map(hex_text).collect();
        if f.len() < 5 {
            continue;
        }
        let what = format!("NormalizationTest.txt line {}", n + 1);
        // The conformance clauses of the file's header for NFC and NFD (its columns are numbered from 1).
        for (from, c, d) in [(0, 1, 2), (1, 1, 2), (2, 1, 2), (3, 3, 4), (4, 3, 4)] {
            assert_eq!(nfc(&f[from]), f[c], "{what}: NFC of column {}", from + 1);
            assert_eq!(nfd(&f[from]), f[d], "{what}: NFD of column {}", from + 1);
            assert_eq!(is_nfc(&f[from]), f[from] == f[c], "{what}");
            assert_eq!(is_nfd(&f[from]), f[from] == f[d], "{what}");
        }
        if part == 1 {
            part1.insert(f[0].chars().next().unwrap());
        }
        // Every case in one long text (a character nothing composes with keeps them apart).
        all += &format!("日{}", f[0]);
        all_c += &format!("日{}", f[1]);
        all_d += &format!("日{}", f[2]);
        cases += 1;
    }
    assert_eq!(cases, 20034, "every case of the 17.0.0 file, none skipped");
    assert!(nfc(&all) == all_c && nfd(&all) == all_d);
    // Characters part 1 does not list are their own normal forms.
    for c in (0..0x11_0000u32).filter_map(char::from_u32).filter(|c| !part1.contains(c)) {
        let s = c.to_string();
        assert!(nfc(&s) == s && nfd(&s) == s && is_nfc(&s) && is_nfd(&s), "{c:?}");
    }
}

/// UAX #15's steps written out again, one character at a time, as plain as they read.
fn plain_normal_form(s: &str, compose: bool) -> String {
    let mut v: Vec<(char, u8)> = Vec::new();
    for c in s.chars() {
        norm::decompose(c, |c, ccc| {
            // Put it before every mark of a higher class since the last starter.
            let mut at = v.len();
            while ccc != 0 && at > 0 && v[at - 1].1 > ccc {
                at -= 1;
            }
            v.insert(at, (c, ccc));
        });
    }
    let mut i = 1;
    while compose && i < v.len() {
        let whole = (0..i).rev().find(|&j| v[j].1 == 0).and_then(|j| {
            let blocked = v[j + 1..i].iter().any(|x| x.1 == 0 || x.1 >= v[i].1);
            let pair = format!("{}{}", v[j].0, v[i].0);
            let one = nfc(&pair);
            let mut cs = one.chars();
            (!blocked && one.chars().count() == 1).then(|| (j, cs.next().unwrap()))
        });
        match whole {
            Some((j, c)) => {
                v[j].0 = c;
                v.remove(i);
            }
            None => i += 1,
        }
    }
    v.into_iter().map(|x| x.0).collect()
}

#[test]
fn normal_forms_of_random_text() {
    // Letters, marks of several classes, jamo, syllables, exclusions, and starters whose decomposition starts with a
    // mark or that compose with what comes before.
    let pool: Vec<char> =
        "aeo\u{E9}\u{1EAD}\u{212B}\u{300}\u{301}\u{302}\u{323}\u{327}\u{338}\u{345}\u{344}\u{1100}\u{1161}\u{11A8}\
        가각\u{915}\u{93C}\u{958}\u{9C7}\u{9BE}\u{9CB}\u{F71}\u{F72}\u{F73}\u{F81}\u{2ADC}\u{FB2C}\u{3099}か\u{16121}\
        \u{113C2}\u{113C5}\u{1D15E}\u{1D165}α\u{1FB7} \n日😀"
            .chars()
            .collect();
    let mut x = 0x9E37_79B9u32;
    let mut rnd = |n: usize| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as usize % n
    };
    let (mut kept, mut moved) = (0, 0);
    for _ in 0..40_000 {
        let s: String = (0..1 + rnd(9)).map(|_| pool[rnd(pool.len())]).collect();
        let (c, d) = (nfc(&s), nfd(&s));
        assert_eq!(c, plain_normal_form(&s, true), "{s:?}");
        assert_eq!(d, plain_normal_form(&s, false), "{s:?}");
        assert!(is_nfc(&c) && is_nfd(&d) && nfc(&d) == c && nfd(&c) == d, "{s:?}");
        assert!(c.len() <= 3 * s.len() && d.len() <= 3 * s.len());
        // Borrowed exactly when nothing changes.
        assert_eq!(matches!(c, std::borrow::Cow::Borrowed(_)), c == s);
        assert_eq!(matches!(d, std::borrow::Cow::Borrowed(_)), d == s);
        *(if c == s { &mut kept } else { &mut moved }) += 1;
    }
    assert!(kept > 1000 && moved > 1000, "{kept} {moved}");
}

#[test]
fn normalization_edges() {
    assert_eq!((nfc(""), nfd("")), ("".into(), "".into()));
    assert!(is_nfc("plain") && is_nfd("plain") && is_nfc("é") && !is_nfd("é") && !is_nfc("e\u{301}"));
    // A long run of marks is put in order in one go (and stays whole).
    let marks = "\u{301}\u{323}".repeat(50_000);
    let d = format!("a{marks}");
    let want = format!("a{}{}", "\u{323}".repeat(50_000), "\u{301}".repeat(50_000));
    assert_eq!(nfd(&d), want);
    assert_eq!(nfc(&d), format!("\u{1EA1}{}{}", "\u{323}".repeat(49_999), "\u{301}".repeat(50_000)));
    assert_eq!((combining_class('\u{345}'), combining_class('é'), combining_class('\u{10FFFF}')), (240, 0, 0));
}

#[test]
fn case_folding() {
    assert_eq!(fold_case("Straße ẞ ΣΊΣΥΦΟΣ İIıi ŉ ﬃ Ա և Ꭰ ꭰ"), "strasse ss σίσυφοσ i\u{307}iıi ʼn ffi ա եւ Ꭰ Ꭰ");
    let same = "plain ß".replace('ß', "ss");
    assert!(matches!(fold_case(&same), std::borrow::Cow::Borrowed(_)));
    let (mut changed, mut most) = (0, 0);
    for c in (0..0x11_0000u32).filter_map(char::from_u32) {
        let s = c.to_string();
        let f = fold_case(&s).into_owned();
        assert_eq!(fold_case(&f), f, "{c:?} folds once");
        changed += usize::from(f != s);
        most = most.max(f.len() as isize - 3 * s.len() as isize);
        // A newer Rust may know cases of characters that these tables' version leaves unassigned: they fold to themselves.
        if general_category(c) == GeneralCategory::Unassigned {
            assert_eq!(f, s, "{c:?}");
            continue;
        }
        // Either case folds alike (but for the characters whose one-to-one mapping the folding leaves out).
        if f.chars().count() == 1 && !matches!(c, 'ı' | '\u{13A0}'..='\u{13FD}' | '\u{AB70}'..='\u{ABBF}') {
            let lower: String = c.to_lowercase().collect();
            assert_eq!(fold_case(&lower), f, "{c:?}");
        }
    }
    assert_eq!(changed, 1585, "CaseFolding.txt 17.0.0: 1481 C and 104 F lines");
    assert!(most <= 0, "folding at most triples the bytes");
}

/// The key of a whole text: NFD, folded, NFD.
fn plain_key(s: &str, match_case: bool) -> String {
    let d = nfd(s).into_owned();
    if match_case {
        return d;
    }
    nfd(&fold_case(&d)).into_owned()
}

/// [`find`] as its documentation says it, every pair of boundaries tried.
fn plain_find(s: &str, q: &str, o: FindOptions) -> Vec<std::ops::Range<usize>> {
    let b = boundaries(s);
    let want = plain_key(q, o.match_case);
    let (mut out, mut from) = (Vec::new(), 0);
    while from < b.len() && !q.is_empty() {
        let word = |i: usize| !o.whole_word || is_word_boundary(s, i);
        let hit = (from..b.len()).find_map(|i| {
            let ends = b[i + 1..]
                .iter()
                .position(|&e| plain_key(&s[b[i]..e], o.match_case) == want && word(b[i]) && word(e))?;
            Some((i, i + 1 + ends))
        });
        let Some((i, j)) = hit else { break };
        out.push(b[i]..b[j]);
        from = j;
    }
    out
}

const FOUR: [FindOptions; 4] = [
    FindOptions { match_case: false, whole_word: false },
    FindOptions { match_case: true, whole_word: false },
    FindOptions { match_case: false, whole_word: true },
    FindOptions { match_case: true, whole_word: true },
];

#[test]
fn find_by_hand() {
    let all = |t: &str, q: &str, o: usize| -> Vec<usize> {
        let v: Vec<_> = find(t, q, FOUR[o]).collect();
        assert_eq!(v, plain_find(t, q, FOUR[o]), "{q:?} in {t:?}");
        v.iter().flat_map(|r| [r.start, r.end]).collect()
    };
    assert_eq!(all("aaaaa", "aa", 0), [0, 2, 2, 4]);
    assert_eq!(all("abababac", "ABABAC", 0), [2, 8]);
    assert_eq!(all("abababac", "ABABAC", 1), [0usize; 0]);
    assert_eq!(all("", "a", 0), [0usize; 0]);
    assert_eq!(all("abc", "", 0), [0usize; 0]);
    assert_eq!(all("Maß, MASS", "s", 0), [8, 9, 9, 10]);
    assert_eq!(all("Maß, MASS", "ss", 0), [2, 4, 8, 10]);
    assert_eq!(all("ﬃ office", "ffi", 0), [0, 3, 5, 8]);
    assert_eq!(all("ﬃ office", "fi", 0), [6, 8]);
    assert_eq!(all("caf\u{E9} cafe\u{301} cafe", "CAFE\u{301}", 0), [0, 5, 6, 12]);
    assert_eq!(all("caf\u{E9} cafe\u{301} cafe", "cafe", 0), [13, 17]);
    assert_eq!(all("각가", "가", 0), [3, 6]); // not the first two jamo of 각
    assert_eq!(all("a\r\nb\nc", "\n", 0), [4, 5]); // CR LF is one cluster
    assert_eq!(all("a\r\nb\nc", "B\nC", 0), [3, 6]);
    assert_eq!(all("can't can foo.bar foo_bar foo", "can", 2), [6, 9]);
    assert_eq!(all("can't can foo.bar foo_bar foo", "foo", 2), [26, 29]);
    assert_eq!(all("a can can", "can can", 2), [2, 9]);
    assert_eq!(all("日本語", "本", 2), [3, 6]);
    assert_eq!(all("👍🏽 👍", "👍", 0), [9, 13]);
    assert_eq!(all("🇫🇷🇯🇵", "🇯🇵", 0), [8, 16]);
    assert_eq!(all("\u{3B1}\u{345} αι", "ΑΙ", 0), [0, 4, 5, 9]);
}

#[test]
fn find_random_against_plain() {
    let pool = [
        "a", "A", "b", "B", "s", "S", "ß", "ẞ", "ss", "i", "I", "İ", "\u{307}", "é", "e", "E", "\u{301}", "\u{323}",
        "\u{345}", "α", "Ι", "ᾳ", "σ", "ς", "Σ", " ", ".", "'", "\n", "\r", "가", "각", "\u{11A8}", "ﬁ", "f", "日",
        "\u{200D}", "🇫", "\u{F73}", "\u{F71}", "\u{F72}", "1",
    ];
    let mut x = 0x1234_5679u32;
    let mut rnd = |n: usize| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as usize % n
    };
    let mut hits = [0; 4];
    for round in 0..30_000 {
        // A few words of the pool only, so that matches are common and overlap.
        let few: Vec<&str> = (0..2 + rnd(5)).map(|_| pool[rnd(pool.len())]).collect();
        let text: String = (0..rnd(24)).map(|_| few[rnd(few.len())]).collect();
        let query: String = (0..1 + rnd(4)).map(|_| few[rnd(few.len())]).collect();
        // Clusters' keys join into the text's, which is what the search counts on.
        for case in [false, true] {
            let joined: String = graphemes(&text).map(|g| plain_key(g, case)).collect();
            assert_eq!(joined, plain_key(&text, case), "{text:?}");
        }
        let o = FOUR[round % 4];
        let got: Vec<_> = find(&text, &query, o).collect();
        assert_eq!(got, plain_find(&text, &query, o), "{query:?} in {text:?}, {o:?}");
        hits[round % 4] += got.len();
        // A match at the start, as type-ahead takes it.
        let b = boundaries(&text);
        let want = plain_key(&query, false);
        let plain = b.iter().copied().find(|&e| plain_key(&text[..e], false) == want);
        assert_eq!(match_prefix(&text, &query), plain, "{query:?} starts {text:?}");
    }
    assert!(hits.iter().all(|&h| h > 1000), "{hits:?}");
}

#[test]
fn find_takes_linear_time() {
    // Texts that a naive search, or one asking each match's word boundaries anew, would take hours over.
    let a = "a".repeat(1 << 20);
    let o = FindOptions::default();
    assert_eq!(find(&a, &format!("{}b", "a".repeat(50_000)), o).count(), 0);
    assert_eq!(find(&a, &"a".repeat(1 << 19), o).count(), 2);
    let dots = "a.".repeat(1 << 18);
    assert_eq!(find(&dots, "a", FindOptions { whole_word: true, ..o }).count(), 0);
    let marks = format!("e{}", "\u{301}\u{323}".repeat(1 << 18));
    assert_eq!(find(&marks, "e", o).count(), 0);
    assert_eq!(find(&marks, &marks, o).count(), 1);
}
