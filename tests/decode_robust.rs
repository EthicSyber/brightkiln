//! "Fuzz-lite": deterministic mutation of valid inputs. Decoders must return Err or a valid
//! surface, never panic, hang or over-allocate. (Real coverage-guided fuzzing lives in fuzz/.)
use brightkiln::{imageio, Color, Surface};
use std::ptr::null;
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(src: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut v = src.to_vec();
    for _ in 0..1 + rng.below(8) {
        if v.is_empty() {
            break;
        }
        match rng.below(4) {
            0 => {
                let i = rng.below(v.len());
                v[i] ^= 1 << rng.below(8);
            }
            1 => {
                let i = rng.below(v.len());
                v[i] = rng.next() as u8;
            }
            2 => v.truncate(rng.below(v.len())),
            _ => {
                let i = rng.below(v.len() + 1);
                v.insert(i, rng.next() as u8);
            }
        }
    }
    v
}

fn sample_png() -> Vec<u8> {
    let mut s = Surface::new(16, 12);
    s.fill(Color::new(30, 60, 90, 255));
    s.circle(8, 6, 4, Color::new(255, 0, 0, 255));
    imageio::encode_png(&s).unwrap()
}

#[test]
fn mutated_pngs_never_panic() {
    let base = sample_png();
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let t = Instant::now();
    let mut ok = 0;
    for _ in 0..4000 {
        if imageio::decode(&mutate(&base, &mut rng)).is_ok() {
            ok += 1;
        }
    }
    assert!(t.elapsed() < Duration::from_secs(60), "decoder too slow on mutated input");
    eprintln!("mutated PNGs decoding successfully: {ok}/4000");
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A PNG whose header claims enormous dimensions (valid CRC) must be refused by our limits.
#[test]
fn decompression_bomb_headers_are_refused() {
    let mut png = sample_png();
    for (w, h) in [(16385u32, 16385u32), (u32::MAX >> 1, 1 << 20), (1 << 30, 1 << 30)] {
        png[16..20].copy_from_slice(&w.to_be_bytes());
        png[20..24].copy_from_slice(&h.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        let t = Instant::now();
        assert!(imageio::decode(&png).is_err(), "{w}x{h} should be refused");
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn mutated_fonts_are_handled_by_the_ffi_boundary() {
    let ttf = include_bytes!("assets/DejaVuSans.ttf");
    let mut rng = Rng(0xDEADBEEFCAFEF00D);
    let mut loaded = 0;
    for _ in 0..150 {
        // mutate only the header/table directory region, where parsers are most fragile
        let mut v = ttf[..4096].to_vec();
        for _ in 0..1 + rng.below(6) {
            let i = rng.below(v.len());
            v[i] = rng.next() as u8;
        }
        unsafe {
            let f = brightkiln::bk_font_load(v.as_ptr(), v.len());
            if !f.is_null() {
                loaded += 1;
                brightkiln::bk_font_free(f);
            }
        }
    }
    eprintln!("truncated/mutated fonts that still loaded: {loaded}/150");
    let _ = null::<u8>();
}

// ---------------------------------------------------------------------------------------------------------
// Fonts with broken metrics. These run with overflow checks on (debug builds, like the fuzzer), which is how a
// subtraction overflow inside the font library showed up as a panic.

mod font_metrics {
    use brightkiln::{Color, Font, Surface};

    const DEJAVU: &[u8] = include_bytes!("assets/DejaVuSans.ttf");

    /// What the fuzz target does with a font it manages to load.
    fn use_font(data: &[u8]) -> bool {
        match Font::from_bytes(data) {
            Ok(mut f) => {
                let mut s = Surface::new(64, 64);
                f.draw(&mut s, "Hello, fuzz!\nline 2", 0, 0, 20.0, Color::new(255, 255, 255, 255));
                let _ = f.measure("Hello", 20.0);
                true
            }
            Err(_) => false,
        }
    }

    /// Where a table's bytes start in an sfnt font file.
    fn table_offset(font: &[u8], tag: &[u8; 4]) -> Option<usize> {
        let n = u16::from_be_bytes([font[4], font[5]]) as usize;
        (0..n).find_map(|i| {
            let rec = 12 + i * 16;
            (&font[rec..rec + 4] == tag)
                .then(|| u32::from_be_bytes(font[rec + 8..rec + 12].try_into().unwrap()) as usize)
        })
    }

    #[test]
    fn the_input_the_fuzzer_found_is_refused_without_panicking() {
        // "OTTO" plus two bytes: a font header with no tables at all
        assert!(!use_font(&[0x4f, 0x54, 0x54, 0x4f, 0x74, 0x0a]));
    }

    #[test]
    fn a_real_font_still_loads_and_measures() {
        assert!(use_font(DEJAVU));
        let mut f = Font::from_bytes(DEJAVU).unwrap();
        assert!(f.measure("Hello", 20.0).0 > 20);
    }

    #[test]
    fn a_font_whose_metric_count_is_zero_is_refused() {
        let mut bad = DEJAVU.to_vec();
        let hhea = table_offset(&bad, b"hhea").expect("DejaVu has an hhea table");
        bad[hhea + 34] = 0;
        bad[hhea + 35] = 0; // numberOfHMetrics = 0
        assert!(!use_font(&bad));
    }

    #[test]
    fn a_font_without_horizontal_metrics_tables_is_refused() {
        for tag in [b"hhea", b"hmtx"] {
            let mut bad = DEJAVU.to_vec();
            let n = u16::from_be_bytes([bad[4], bad[5]]) as usize;
            let rec = (0..n).map(|i| 12 + i * 16).find(|r| &bad[*r..*r + 4] == tag).unwrap();
            bad[rec..rec + 4].copy_from_slice(b"xxxx"); // the table is no longer found under its name
            assert!(!use_font(&bad), "a font without {} must be refused", String::from_utf8_lossy(tag));
        }
    }

    #[test]
    fn damaging_the_font_header_and_metrics_never_panics() {
        let hhea = table_offset(DEJAVU, b"hhea").unwrap();
        let head = table_offset(DEJAVU, b"head").unwrap();
        let ranges = [0..400, hhea..hhea + 36, head..head + 54];
        for range in ranges {
            for i in range {
                for value in [0x00u8, 0xff, 0x01, 0x80] {
                    let mut data = DEJAVU.to_vec();
                    data[i] = value;
                    // may load or be refused; it must not panic
                    if std::panic::catch_unwind(|| use_font(&data)).is_err() {
                        panic!("byte {i} set to {value:#04x} makes the font code panic");
                    }
                }
            }
        }
    }
}
