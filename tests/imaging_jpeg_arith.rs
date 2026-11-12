//! Arithmetic-coded JPEG decoding: every file decodes to exactly the pixels of its Huffman-coded twin (the same
//! coefficients), whole or in pieces, with any conditioning; DAC segments; damage; messages.
#![allow(clippy::needless_range_loop)]

mod jpeg_writer;

use brightkiln::imaging::jpeg::{self, Coding, DecodeOptions, Process};
use brightkiln::imaging::ErrorKind;
use jpeg_writer::*;
use proptest::prelude::*;

/// Decodes the twins; the arithmetic one also strictly and in pieces with snapshots.
fn check_twin(s: &Spec, o: ArOpts) -> (Enc, Vec<u8>) {
    let e = encode(s);
    let (f, _) = arith_seq(s, &e, o);
    let opts = DecodeOptions::default();
    let want = jpeg::decode(&e.file, &opts).unwrap();
    let strict = DecodeOptions { strict: true, ..opts };
    let got = jpeg::decode(&f, &strict).unwrap_or_else(|err| panic!("{s:?} {o:?}: {err}"));
    assert_eq!(got.raster, want.raster, "{s:?} {o:?}");
    assert!(got.warnings.is_empty());
    assert_eq!(got.header.coding, Coding::Arithmetic);
    assert_eq!(got.header.process, Process::Extended);
    assert_eq!(jpeg::probe(&f).unwrap().coding, Coding::Arithmetic);
    let p = pieces_with_snapshots(&f, &[1, 3, 17, 700], &opts).unwrap();
    assert_eq!(p.raster, got.raster);
    (e, f)
}

const DACS: [Dac; 4] = [Dac::None, Dac::Explicit, Dac::Random(3), Dac::Random(4)];

#[test]
fn sequential_files_equal_their_huffman_twins() {
    let mut n = 0;
    for (ci, color) in COLORS.iter().enumerate() {
        for hv in [None, Some(vec![(2, 2), (1, 1), (1, 1), (2, 2)]), Some(vec![(1, 2), (2, 1), (1, 1), (1, 1)])] {
            for twelve in [false, true] {
                let mut s = Spec::new(37 + ci * 5, 29 + ci * 3, *color);
                if let Some(hv) = &hv {
                    if color.comps() == 1 {
                        continue;
                    }
                    s.hv = hv[..color.comps()].to_vec();
                }
                if twelve {
                    s.precision = 12;
                }
                s.seed = n as u64;
                s.kind = n as u32 % 3;
                s.interleave = n % 4 != 3;
                s.restart = [0, 1, 3, 7][n % 4];
                s.quality = [90, 50, 10][n % 3];
                check_twin(&s, ArOpts { dac: DACS[n % 4], strip: n % 2 == 0 });
                n += 1;
            }
        }
    }
}

fn random_case(w: usize, h: usize, ci: usize, hv_seed: u64, twelve: bool, restart: u16, seed: u64) -> Spec {
    let color = COLORS[ci % COLORS.len()];
    let mut r = Lcg(hv_seed);
    let mut s = Spec::new(w, h, color);
    if color.comps() > 1 {
        s.hv = (0..color.comps()).map(|_| (1 + r.below(2) as usize, 1 + r.below(2) as usize)).collect();
    }
    s.precision = if twelve { 12 } else { 8 };
    s.interleave = r.below(4) != 0;
    s.restart = restart;
    s.quality = 5 + r.below(95);
    s.seed = seed;
    s.kind = r.below(3);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn random_files_equal_their_twins(
        w in 1usize..90, h in 1usize..70, ci in 0usize..8, hv_seed: u64, twelve: bool, restart in 0u16..6,
        seed: u64, dac in 0u64..6, strip: bool, sizes in prop::collection::vec(1usize..400, 1..4),
    ) {
        let s = random_case(w, h, ci, hv_seed, twelve, restart, seed);
        let dac = match dac { 0 => Dac::None, 1 => Dac::Explicit, d => Dac::Random(d * 7 + seed) };
        let (_, f) = check_twin(&s, ArOpts { dac, strip });
        let o = DecodeOptions::default();
        same(&jpeg::decode(&f, &o), &in_pieces(&f, &sizes, &o));
    }
}

/// The DAC segment's position in a file.
fn dac_at(f: &[u8]) -> usize {
    seg_walk(f, |m| m == 0xCC)
}

#[test]
fn conditioning_segments() {
    let s = Spec { seed: 4, kind: 1, ..Spec::new(40, 24, Color::Jfif) };
    let e = encode(&s);
    let want = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap().raster;
    // random conditioning decodes right only with its DAC segment
    let (f, _) = arith_seq(&s, &e, ArOpts { dac: Dac::Random(11), strip: true });
    assert_eq!(jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster, want);
    let i = dac_at(&f);
    let len = (f[i + 2] as usize) << 8 | f[i + 3] as usize;
    let mut g = f.clone();
    g.drain(i..i + 2 + len);
    assert_ne!(jpeg::decode(&g, &DecodeOptions::default()).map(|d| d.raster).ok(), Some(want.clone()));
    // a DAC segment before the frame header works as well
    let mut early = f[..2].to_vec();
    early.extend(&f[i..i + 2 + len]);
    early.extend(&g[2..]);
    assert_eq!(jpeg::decode(&early, &DecodeOptions::default()).unwrap().raster, want);
    // malformed segments: errors at the segment, in any file
    let (d, _) = arith_seq(&s, &e, ArOpts { dac: Dac::Explicit, strip: false });
    let i = dac_at(&d);
    let with_body = |f: &[u8], at: usize, body: &[u8]| {
        let len = (f[at + 2] as usize) << 8 | f[at + 3] as usize;
        let mut g = f[..at].to_vec();
        g.extend([0xFF, 0xCC]);
        g.extend(((body.len() + 2) as u16).to_be_bytes());
        g.extend(body);
        g.extend(&f[at + 2 + len..]);
        g
    };
    for (body, msg) in [
        (&[0x00, 0x10, 0x01][..], "the DAC segment's length is not a multiple of 2"),
        (&[0x20, 0x10], "a DAC segment's table class 2 is not 0 or 1"),
        (&[0x04, 0x10], "arithmetic conditioning table 4 is past 3"),
        (&[0x01, 0x23], "DC conditioning bounds L 3, U 2 are not valid (0 <= L <= U <= 15)"),
        (&[0x11, 0], "AC conditioning Kx 0 is not valid (1 to 63)"),
        (&[0x13, 64], "AC conditioning Kx 64 is not valid (1 to 63)"),
    ] {
        let e2 = jpeg::decode(&with_body(&d, i, body), &DecodeOptions::default()).unwrap_err();
        assert_eq!(e2.message, msg);
        assert_eq!(e2.offset, Some(i as u64));
        assert_eq!(e2.kind, ErrorKind::Format);
    }
    // an empty DAC segment and the extreme bounds are fine
    let ok = |body: &[u8]| jpeg::decode(&with_body(&d, i, body), &DecodeOptions::default()).map(|d| d.raster);
    assert_eq!(ok(&[]).unwrap(), want);
    assert_eq!(ok(&[0x00, 0x10, 0x10, 5]).unwrap(), want);
    assert!(ok(&[0x00, 0xFF, 0x13, 63]).is_ok());
    // in a Huffman-coded file a valid DAC segment is ignored and a malformed one is an error
    let at = seg_walk(&e.file, |m| m == 0xDA);
    let mut h = e.file[..at].to_vec();
    h.extend([0xFF, 0xCC, 0, 4, 0x00, 0x55]);
    h.extend(&e.file[at..]);
    let dh = jpeg::decode(&h, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap();
    assert_eq!(dh.raster, want);
    assert_eq!(dh.header.coding, Coding::Huffman);
    h[at + 5] = 0x56;
    assert_eq!(err_msg(&h), "DC conditioning bounds L 6, U 5 are not valid (0 <= L <= U <= 15)");
}

/// An 8 x 8 grey arithmetic-coded file whose scan data is `data`.
fn grey_with_data(data: &[u8]) -> Vec<u8> {
    let s = Spec::new(8, 8, Color::Grey);
    let (f, scans) = arith_seq(&s, &encode(&s), ArOpts { dac: Dac::None, strip: false });
    let mut g = f[..scans[0]].to_vec();
    g.extend(data);
    g.extend([0xFF, 0xD9]);
    g
}

#[test]
fn coding_errors() {
    // a zero run past the end of the block: no end of block, then 63 zero decisions
    let mut w = ArithW::new();
    w.put(dc_bins(0), false);
    w.put(ac_bins(0), false);
    for k in 1..64 {
        w.put(ac_bins(0) + 3 * (k - 1) + 1, false);
    }
    let f = grey_with_data(&w.finish(false));
    let e = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.message, "an arithmetic-coded zero run goes past the end of its band");
    let p = jpeg::decode(&f, &DecodeOptions { allow_partial: true, ..DecodeOptions::default() }).unwrap();
    assert_eq!(
        p.warnings[0].message,
        "an arithmetic-coded zero run goes past the end of its band; the damaged blocks were skipped"
    );
    assert_eq!(p.raster.to_bytes(), vec![128; 64]);
    // a DC magnitude past 15 bits
    let mut w = ArithW::new();
    let b = dc_bins(0);
    w.put(b, true);
    w.put(b + 1, false);
    w.put(b + 2, true);
    for x in 0..15 {
        w.put(b + 20 + x, true);
    }
    assert_eq!(err_msg(&grey_with_data(&w.finish(false))), "an arithmetic-coded magnitude is too large");
    // an AC magnitude past 15 bits
    let mut w = ArithW::new();
    let a = ac_bins(0);
    w.put(b, false);
    w.put(a, false);
    w.put(a + 1, true);
    w.fixed(false);
    w.put(a + 2, true);
    w.put(a + 2, true);
    for x in 0..14 {
        w.put(a + 189 + x, true);
    }
    assert_eq!(err_msg(&grey_with_data(&w.finish(false))), "an arithmetic-coded magnitude is too large");
    // the largest magnitudes are fine
    let mut w = ArithW::new();
    w.dc(b, &mut 0, (0, 1), 32767);
    w.ac(a, 5, (1, 63), |k| if k == 1 { -32767 } else { 0 });
    assert!(jpeg::decode(&grey_with_data(&w.finish(true)), &DecodeOptions::default()).is_ok());
    // interim limits until the progressive and lossless processes come
    let mut g = grey_file();
    let sof = find(&g, &[0xFF, 0xC0]);
    g[sof + 1] = 0xCA;
    assert_eq!(err_msg(&g), "arithmetic-coded progressive JPEG is not supported yet");
    g[sof + 1] = 0xCB;
    assert_eq!(err_msg(&g), "arithmetic-coded lossless JPEG is not supported yet");
    g[sof + 1] = 0xC9;
    g[sof + 5] = 0;
    g[sof + 6] = 0;
    assert_eq!(
        err_msg(&g),
        "a height of zero (set later by a DNL marker) is not supported yet in arithmetic-coded files"
    );
}

#[test]
fn damage_and_truncation() {
    let (s, e) = restart_file();
    let (f, scans) = arith_seq(&s, &e, ArOpts { dac: Dac::Random(5), strip: true });
    let rst: Vec<usize> =
        (scans[0]..f.len() - 1).filter(|&i| f[i] == 0xFF && (0xD0..=0xD7).contains(&f[i + 1])).collect();
    assert_eq!(rst.len(), 7);
    // interval 2 and the marker after it are lost: interval 2 reads interval 3's data, then the markers disagree
    let mut g = f[..rst[1] + 2].to_vec();
    g.extend(&f[rst[2] + 2..]);
    let o = DecodeOptions::default();
    let err = jpeg::decode(&g, &o).unwrap_err();
    assert_eq!(err.message, "restart marker RST3 where RST2 was expected");
    let po = DecodeOptions { allow_partial: true, ..o };
    let d = jpeg::decode(&g, &po).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].message.ends_with("; the damaged blocks were skipped"));
    let good = good_blocks(&s, &e, &d.raster);
    for (b, ok) in good.iter().enumerate() {
        let interval = (b % 8 + b / 8 * 8) / 2;
        if interval != 2 && interval != 3 {
            assert!(ok, "block {b}");
        }
    }
    for sizes in [vec![1], vec![2, 9], vec![50]] {
        same(&jpeg::decode(&g, &po), &in_pieces(&g, &sizes, &po));
        same(&jpeg::decode(&g, &o), &in_pieces(&g, &sizes, &o));
    }
    // a file cut inside the scan data
    let cut = &f[..(scans[0] + rst[3]) / 2];
    assert_eq!(err_msg(cut), "the file ends inside the scan data");
    let d = jpeg::decode(cut, &po).unwrap();
    assert!(d.warnings[0].message.starts_with("the file ends inside the scan data"));
    same(&jpeg::decode(cut, &po), &in_pieces(cut, &[3, 11], &po));
}
