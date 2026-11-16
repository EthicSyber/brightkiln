//! TIFF CCITT reading (compression 2, 3 and 4): round trips through a test-side encoder over every coding and
//! option, files made by libtiff, damage and the options that are refused.

#[path = "support/tiff_fix.rs"]
mod tiff_fix;

use brightkiln::imaging::tiff::{self, Compression, DecodeOptions, Photometric};
use brightkiln::imaging::{ErrorKind, Mode};
use tiff_fix::*;

fn opts() -> DecodeOptions {
    DecodeOptions::default()
}

/// Grey bytes (one per pixel) for rows (`true` black).
fn grey(rows: &[Vec<bool>]) -> Vec<u8> {
    rows.iter().flat_map(|r| r.iter().map(|&b| if b { 0 } else { 255 })).collect()
}

fn compression(k: FaxKind) -> u16 {
    match k {
        FaxKind::Mh => 2,
        FaxKind::G3 { .. } => 3,
        FaxKind::G4 { .. } => 4,
    }
}

/// A one-page file of `rows` coded as `kind`, in strips of `rps` rows. `black_is_zero` stores white as 1 (each
/// coded "white" run is then black on the page): the encoder is given the rows turned the other way.
fn fax_file(rows: &[Vec<bool>], kind: FaxKind, rps: usize, black_is_zero: bool, lsb: bool) -> (Vec<u8>, FaxStats) {
    let (w, h) = (rows[0].len() as u32, rows.len() as u32);
    let coded: Vec<Vec<bool>> =
        if black_is_zero { rows.iter().map(|r| r.iter().map(|&b| !b).collect()).collect() } else { rows.to_vec() };
    let mut p = page(w, h, 1, 1, black_is_zero as u16).short(259, compression(kind)).long(278, rps as u32);
    if let FaxKind::G3 { k, fill, .. } = kind {
        p = p.long(292, (k > 1) as u32 | (fill as u32) << 2);
    }
    if lsb {
        p = p.short(266, 2);
    }
    let mut stats = FaxStats::default();
    for chunk in coded.chunks(rps) {
        let o = fax(chunk, kind);
        let mut d = o.data;
        if lsb {
            d.iter_mut().for_each(|b| *b = b.reverse_bits());
        }
        p.units.push(d);
        add(&mut stats, &o.stats);
    }
    (LE.build(&[p]), stats)
}

fn add(a: &mut FaxStats, b: &FaxStats) {
    a.pass += b.pass;
    a.horizontal += b.horizontal;
    for (x, y) in a.vertical.iter_mut().zip(b.vertical) {
        *x += y;
    }
    a.makeup += b.makeup;
    a.ext_makeup += b.ext_makeup;
    a.eol += b.eol;
    a.rows_1d += b.rows_1d;
    a.rows_2d += b.rows_2d;
}

/// Rows with runs of given lengths (white first), the pattern shifted on each row.
fn run_rows(w: usize, h: usize, runs: &[usize]) -> Vec<Vec<bool>> {
    (0..h)
        .map(|y| {
            let mut r = Vec::with_capacity(w);
            let mut black = y % 2 == 1;
            let mut i = y;
            while r.len() < w {
                let n = runs[i % runs.len()].min(w - r.len());
                r.extend(std::iter::repeat_n(black, n));
                black = !black;
                i += 1;
            }
            r
        })
        .collect()
}

fn noise_rows(w: usize, h: usize, rng: &mut Rng) -> Vec<Vec<bool>> {
    (0..h).map(|_| (0..w).map(|_| rng.next().is_multiple_of(3)).collect()).collect()
}

/// Rows like the ones above with small shifts: every vertical code, pass and horizontal modes.
fn drift_rows(w: usize, h: usize, rng: &mut Rng) -> Vec<Vec<bool>> {
    let mut rows: Vec<Vec<bool>> = Vec::new();
    let mut edges: Vec<usize> = (0..w / 9).map(|i| i * 9 + 2).collect();
    for _ in 0..h {
        for e in &mut edges {
            *e = (*e as i64 + (rng.next() % 9) as i64 - 4).clamp(0, w as i64) as usize;
        }
        edges.sort_unstable();
        let mut r = vec![false; w];
        for pair in edges.chunks(2) {
            if let [a, b] = pair {
                r[*a..*b].fill(true);
            }
        }
        if rng.next().is_multiple_of(5) {
            // a black stroke that ends here (a pass code on the next row)
            let x = (rng.next() as usize) % w.max(1);
            r[x..(x + 3).min(w)].fill(true);
        }
        rows.push(r);
    }
    rows
}

fn kinds() -> Vec<FaxKind> {
    vec![
        FaxKind::Mh,
        FaxKind::G3 { k: 1, eol: false, fill: false, rtc: false },
        FaxKind::G3 { k: 1, eol: true, fill: false, rtc: true },
        FaxKind::G3 { k: 1, eol: true, fill: true, rtc: true },
        FaxKind::G3 { k: 2, eol: true, fill: false, rtc: true },
        FaxKind::G3 { k: 4, eol: true, fill: true, rtc: true },
        FaxKind::G3 { k: 1000, eol: true, fill: false, rtc: false },
        FaxKind::G4 { eofb: true },
        FaxKind::G4 { eofb: false },
    ]
}

#[test]
fn every_coding_round_trips() {
    let mut rng = Rng(5);
    let mut total = FaxStats::default();
    let runs =
        [0usize, 1, 2, 63, 64, 65, 127, 128, 1727, 1728, 1729, 1791, 1792, 1855, 2559, 2560, 2561, 2623, 2624, 5185];
    for kind in kinds() {
        for (w, h) in [(1usize, 3usize), (7, 4), (8, 5), (9, 6), (31, 7), (200, 30), (2700, 5), (6000, 4)] {
            let sets = [
                vec![vec![false; w]; h],
                vec![vec![true; w]; h],
                noise_rows(w, h, &mut rng),
                drift_rows(w, h, &mut rng),
                text_rows(w, h.max(40), &mut rng)[..h].to_vec(),
                run_rows(w, h, &runs),
            ];
            for rows in &sets {
                for (rps, biz, lsb) in [(h, false, false), (3, true, false), (2, false, true)] {
                    let (f, st) = fax_file(rows, kind, rps, biz, lsb);
                    add(&mut total, &st);
                    let d = tiff::decode(&f, &opts()).unwrap_or_else(|e| panic!("{kind:?} {w}x{h}: {e}"));
                    assert_eq!(d.raster.format().mode, Mode::Grey);
                    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
                    assert_eq!(d.raster.to_bytes(), grey(rows), "{kind:?} {w}x{h} rps {rps} biz {biz} lsb {lsb}");
                }
            }
        }
    }
    // the edge cases happened
    assert!(total.vertical.iter().all(|&n| n > 0), "{:?}", total.vertical);
    assert!(total.pass > 0 && total.horizontal > 0 && total.makeup > 0 && total.ext_makeup > 0);
    assert!(total.rows_1d > 0 && total.rows_2d > 0 && total.eol > 0);
}

#[test]
fn tiles_are_cut_to_the_image() {
    let mut rng = Rng(9);
    let (w, h, tw, th) = (40usize, 27usize, 16usize, 16usize);
    let rows = text_rows(w, h + 30, &mut rng)[..h].to_vec();
    for kind in [FaxKind::G4 { eofb: true }, FaxKind::G3 { k: 2, eol: true, fill: true, rtc: true }] {
        let mut p =
            page(w as u32, h as u32, 1, 1, 0).short(259, compression(kind)).long(322, tw as u32).long(323, th as u32);
        if let FaxKind::G3 { .. } = kind {
            p = p.long(292, 5);
        }
        p.tiled = true;
        for ty in 0..h.div_ceil(th) {
            for tx in 0..w.div_ceil(tw) {
                // tiles are coded at full size (white past the image)
                let t: Vec<Vec<bool>> = (0..th)
                    .map(|y| {
                        (0..tw)
                            .map(|x| rows.get(ty * th + y).and_then(|r| r.get(tx * tw + x)).copied().unwrap_or(false))
                            .collect()
                    })
                    .collect();
                p.units.push(fax(&t, kind).data);
            }
        }
        let d = tiff::decode(&LE.build(&[p]), &opts()).unwrap();
        assert_eq!(d.raster.to_bytes(), grey(&rows));
    }
}

#[test]
fn page_info_and_default_photometric() {
    let mut rng = Rng(2);
    let rows = noise_rows(20, 6, &mut rng);
    let mut p = page(20, 6, 1, 1, 0).short(259, 4).long(278, 6);
    p.tags.retain(|(t, _)| *t != 262);
    p.units.push(fax(&rows, FaxKind::G4 { eofb: true }).data);
    let f = LE.build(&[p]);
    let info = &tiff::pages(&f).unwrap()[0];
    assert_eq!((info.compression, info.photometric), (Compression::Group4, Photometric::WhiteIsZero));
    let d = tiff::decode(&f, &opts()).unwrap();
    assert_eq!(d.raster.to_bytes(), grey(&rows));
    assert!(d.warnings[0].message.contains("no PhotometricInterpretation"), "{:?}", d.warnings);
}

/// Sets `n` bits of `d` at bit `at` to `bits` (high first).
fn put_bits(d: &mut [u8], at: usize, bits: u32, n: usize) {
    for i in 0..n {
        let (byte, bit) = ((at + i) / 8, 7 - (at + i) % 8);
        let v = (bits >> (n - 1 - i)) & 1;
        d[byte] = (d[byte] & !(1 << bit)) | ((v as u8) << bit);
    }
}

/// The byte where strip `k` starts (from the offsets tag of a one-page little-endian file).
fn strip_offset(f: &[u8], k: usize) -> usize {
    let at = u32::from_le_bytes(f[4..8].try_into().unwrap()) as usize;
    let n = u16::from_le_bytes([f[at], f[at + 1]]) as usize;
    let e = (0..n).map(|i| at + 2 + i * 12).find(|&e| u16::from_le_bytes([f[e], f[e + 1]]) == 273).unwrap();
    let count = u32::from_le_bytes(f[e + 4..e + 8].try_into().unwrap()) as usize;
    let v = u32::from_le_bytes(f[e + 8..e + 12].try_into().unwrap()) as usize;
    if count == 1 {
        v
    } else {
        u32::from_le_bytes(f[v + 4 * k..v + 4 * k + 4].try_into().unwrap()) as usize
    }
}

#[test]
fn a_damaged_row_ends_its_strip() {
    let mut rng = Rng(4);
    let (w, h, rps) = (64usize, 12usize, 6usize);
    let rows = drift_rows(w, h, &mut rng);
    for (kind, code, n, msg) in [
        (FaxKind::G4 { eofb: true }, 0b0000001u32, 7, "uncompressed-mode extension"),
        (FaxKind::G3 { k: 2, eol: true, fill: false, rtc: true }, 0b0000001, 7, "uncompressed-mode extension"),
        (FaxKind::Mh, 0b000000001111, 12, "invalid white run code"),
        (FaxKind::G3 { k: 1, eol: true, fill: false, rtc: true }, 0b000000001111, 12, "invalid white run code"),
    ] {
        // damage row 3 of the second strip (image row 9)
        let mut p = page(w as u32, h as u32, 1, 1, 0).short(259, compression(kind)).long(278, rps as u32);
        if let FaxKind::G3 { k, .. } = kind {
            p = p.long(292, (k > 1) as u32);
        }
        let mut bad_bit = 0;
        for (i, chunk) in rows.chunks(rps).enumerate() {
            let mut o = fax(chunk, kind);
            if i == 1 {
                // row 3: a 2D row for the codings that have them
                bad_bit = o.row_bits[3];
                put_bits(&mut o.data, bad_bit, code, n);
            }
            p.units.push(o.data);
        }
        let f = LE.build(&[p]);
        let e = tiff::decode(&f, &opts()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Format);
        assert!(e.message.starts_with("TIFF strip 1: CCITT data has an ") && e.message.contains(msg), "{kind:?}: {e}");
        assert_eq!(e.offset.unwrap() as usize, strip_offset(&f, 1) + bad_bit / 8, "{kind:?}");
        // allow_partial keeps the rows before the damaged one; the strip's later rows are left zero (black)
        let d = tiff::decode(&f, &DecodeOptions { allow_partial: true, ..opts() }).unwrap();
        assert_eq!(d.warnings.len(), 1);
        assert_eq!(d.warnings[0], e);
        let mut want = rows.clone();
        for r in &mut want[9..12] {
            r.fill(true);
        }
        assert_eq!(d.raster.to_bytes(), grey(&want), "{kind:?}");
    }
}

#[test]
fn short_data_rtc_and_eofb() {
    let mut rng = Rng(8);
    let rows = text_rows(48, 40, &mut rng)[..8].to_vec();
    // RTC after 5 of 8 rows: the strip holds 5
    for kind in [
        FaxKind::G3 { k: 1, eol: true, fill: false, rtc: true },
        FaxKind::G3 { k: 2, eol: true, fill: true, rtc: true },
        FaxKind::G4 { eofb: true },
    ] {
        let mut p = page(48, 8, 1, 1, 0).short(259, compression(kind)).long(278, 8);
        if let FaxKind::G3 { k, fill, .. } = kind {
            p = p.long(292, (k > 1) as u32 | (fill as u32) << 2);
        }
        let mut data = fax(&rows[..5], kind).data;
        data.extend([0xAB; 6]); // junk after the end is ignored
        p.units.push(data);
        let f = LE.build(&[p]);
        let e = tiff::decode(&f, &opts()).unwrap_err();
        assert_eq!(e.message, "TIFF strip 0 holds only 5 of its 8 rows", "{kind:?}");
        let d = tiff::decode(&f, &DecodeOptions { allow_partial: true, ..opts() }).unwrap();
        let mut want = rows.clone();
        for r in &mut want[5..] {
            r.fill(true);
        }
        assert_eq!(d.raster.to_bytes(), grey(&want));
    }
    // data cut inside a row
    let mut p = page(48, 8, 1, 1, 0).short(259, 4).long(278, 8);
    let o = fax(&rows, FaxKind::G4 { eofb: false });
    let cut = o.row_bits[6] / 8 + 1;
    p.units.push(o.data[..cut].to_vec());
    let f = LE.build(&[p]);
    let e = tiff::decode(&f, &opts()).unwrap_err();
    assert!(e.message.starts_with("TIFF strip 0"), "{e}");
    let d = tiff::decode(&f, &DecodeOptions { allow_partial: true, ..opts() }).unwrap();
    assert_eq!(&d.raster.to_bytes()[..6 * 48], &grey(&rows)[..6 * 48]);
}

#[test]
fn refused_variants_name_their_tag() {
    let rows = vec![vec![false; 8]; 2];
    let at = |f: &[u8], tag: u16| {
        let e = tiff::decode(f, &opts()).unwrap_err();
        let o = e.offset.unwrap() as usize;
        assert_eq!(u16::from_le_bytes([f[o], f[o + 1]]), tag, "{e}");
        e
    };
    for (c, t) in [(3u16, 292u16), (4, 293)] {
        let mut p = page(8, 2, 1, 1, 0).short(259, c).long(t, 2);
        p.units.push(fax(&rows, FaxKind::G4 { eofb: true }).data);
        let e = at(&LE.build(&[p]), t);
        assert!(e.message.contains("uncompressed mode"), "{e}");
    }
    let mut p = page(8, 2, 8, 1, 0).short(259, 4);
    p.units.push(vec![0; 4]);
    let e = at(&LE.build(&[p]), 258);
    assert!(e.message.contains("CCITT data must be 1-bit grey"), "{e}");
    let mut p = page(8, 2, 1, 1, 3).short(259, 4).tag(320, V::Short(vec![0; 6]));
    p.units.push(vec![0; 4]);
    let e = at(&LE.build(&[p]), 262);
    assert!(e.message.contains("only 1-bit grey"), "{e}");
}

// ---- files made by libtiff (Pillow and tiffcp), with the pixels libtiff reads from them ----

/// (name, file, width, height, rows packed 1 bit per pixel with 1 = black).
type Made = (&'static str, &'static [u8], u32, u32, &'static [u8]);

include!("support/tiff_libtiff_fax.rs");

#[test]
fn files_made_by_libtiff() {
    for &(name, file, w, h, want) in LIBTIFF_FAX {
        let d = tiff::decode(file, &opts()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((d.raster.width(), d.raster.height()), (w, h), "{name}");
        let rows: Vec<Vec<bool>> = want
            .chunks(w.div_ceil(8) as usize)
            .map(|r| (0..w as usize).map(|x| r[x / 8] >> (7 - x % 8) & 1 == 1).collect())
            .collect();
        assert_eq!(d.raster.to_bytes(), grey(&rows), "{name}");
        assert!(d.warnings.is_empty(), "{name}: {:?}", d.warnings);
    }
}
