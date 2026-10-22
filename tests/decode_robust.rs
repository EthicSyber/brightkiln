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
