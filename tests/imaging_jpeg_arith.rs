//! Arithmetic-coded JPEG decoding: every file decodes to exactly the pixels of its Huffman-coded twin (the same
//! coefficients or samples), whole or in pieces, with any conditioning, for the sequential, progressive and lossless
//! processes and with the height in a DNL marker; scaled output; DAC segments; damage; messages.
#![allow(clippy::needless_range_loop)]

mod jpeg_writer;

use brightkiln::imaging::jpeg::{self, Coding, DecodeOptions, Process};
use brightkiln::imaging::{ErrorKind, Limits};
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
    // a progressive refinement whose zero run passes the end of its band (8 x 8 grey: one DC scan, then 1..=5)
    let s = Spec::new(8, 8, Color::Grey);
    let e = encode(&s);
    let script = [ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 5, 0, 1), ps(&[0], 1, 5, 1, 0)];
    let (f, scans) = arith_prog(&s, &e, &script, ArOpts { dac: Dac::None, strip: false });
    // the first AC scan: an end of block at once; the refinement: no end of block, then five zero decisions
    let a = ac_bins(0);
    let mut w = ArithW::new();
    w.put(a, true);
    let mut g = f[..scans[1]].to_vec();
    g.extend(w.finish(false));
    g.extend(&f[data_end(&f, scans[1])..scans[2]]);
    let mut w = ArithW::new();
    w.put(a, false);
    for k in 1..=5 {
        w.put(a + 3 * (k - 1) + 1, false);
    }
    g.extend(w.finish(false));
    g.extend([0xFF, 0xD9]);
    assert_eq!(err_msg(&g), "an arithmetic-coded zero run goes past the end of its band");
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

// ---------------------------------------------------------------- progressive, lossless, DNL (piece 2c3a2)

/// Every DAC kind, with trailing zero bytes stripped and kept.
fn all_opts() -> Vec<ArOpts> {
    DACS.iter().flat_map(|&dac| [false, true].map(|strip| ArOpts { dac, strip })).collect()
}

/// An arithmetic-coded file decodes strictly with no warnings to exactly its Huffman twin's pixels, whole and in
/// pieces with snapshots.
fn check_arith(f: &[u8], twin: &[u8], process: Process, o: &DecodeOptions, what: &str) -> jpeg::Decoded {
    let want = jpeg::decode(twin, o).unwrap();
    let strict = DecodeOptions { strict: true, ..*o };
    let got = jpeg::decode(f, &strict).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert!(got.warnings.is_empty(), "{what}: {:?}", got.warnings);
    assert!(got.raster == want.raster, "{what}: differs from its Huffman twin");
    assert_eq!((got.header.coding, got.header.process), (Coding::Arithmetic, process), "{what}");
    assert_eq!(got.header.height, want.header.height);
    let p = pieces_with_snapshots(f, &[1, 3, 17, 700], o).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert!(p.raster == got.raster, "{what}: pieces differ");
    got
}

/// A progressive twin under every DAC kind and strip setting, against the Huffman progressive and sequential files.
fn check_prog_arith(s: &Spec, script: &[PScan]) {
    let e = encode(s);
    let huff = prog_file(s, &e, script, 0).file;
    let seq = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap();
    for o in all_opts() {
        let (f, _) = arith_prog(s, &e, script, o);
        let d = check_arith(&f, &huff, Process::Progressive, &DecodeOptions::default(), &format!("{s:?} {o:?}"));
        assert!(d.raster == seq.raster);
    }
}

#[test]
fn progressive_files_equal_their_huffman_twins() {
    let mut n = 0u64;
    for (ci, color) in COLORS.iter().enumerate() {
        for hv in [None, Some(vec![(2, 2), (1, 1), (1, 1), (2, 2)]), Some(vec![(1, 2), (2, 1), (1, 1), (1, 1)])] {
            if hv.is_some() && color.comps() == 1 {
                continue;
            }
            n += 1;
            let mut s = prog_case(
                33 + ci * 5,
                21 + ci * 3,
                ci,
                vec![(1, 1); 4],
                n.is_multiple_of(2),
                [0, 1, 3][n as usize % 3],
                n,
            );
            if let Some(hv) = &hv {
                s.hv = hv[..color.comps()].to_vec();
            }
            check_prog_arith(&s, &std_script(&s));
            check_prog_arith(&s, &random_script(&s, n * 31));
        }
    }
}

/// A lossless twin under every DAC kind and strip setting.
fn check_ll_arith(s: &Spec, pred: u8, pt: u8) {
    let le = encode_lossless(s, pred, pt);
    for o in all_opts() {
        let a = arith_lossless(s, &le, o);
        check_arith(
            &a.file,
            &le.file,
            Process::Lossless,
            &DecodeOptions::default(),
            &format!("{s:?} {pred} {pt} {o:?}"),
        );
    }
}

#[test]
fn lossless_files_equal_their_huffman_twins() {
    let mut n = 0u64;
    for precision in 2..=16u8 {
        for pred in 1..=7u8 {
            n += 1;
            let color = COLORS[n as usize % COLORS.len()];
            let mut s = Spec {
                precision,
                seed: n,
                kind: (n % 3) as u32,
                ..Spec::new(13 + (n % 7) as usize, 9 + (n % 5) as usize, color)
            };
            s.restart = [0, 1, 5, 11][n as usize % 4];
            s.interleave = !n.is_multiple_of(5);
            if color.comps() > 1 && n.is_multiple_of(3) {
                s.hv = [(2, 1), (1, 1), (1, 2), (2, 2)][..color.comps()].to_vec();
            }
            check_ll_arith(&s, pred, (n % precision as u64) as u8);
        }
    }
    // the extremes: 16-bit differences of +-32768 and wide classes
    let s = Spec { precision: 16, seed: 3, kind: 2, ..Spec::new(17, 6, Color::Grey) };
    for pt in [0, 15] {
        check_ll_arith(&s, 1, pt);
    }
}

#[test]
fn scaled_output_equals_the_huffman_twins() {
    let mut n = 0u64;
    for color in [Color::Grey, Color::Jfif, Color::CmykApp14] {
        for scale in SCALES {
            n += 1;
            let mut s = prog_case(41, 27, 0, vec![(1, 1); 4], n.is_multiple_of(2), (n % 3) as u16, n);
            s.color = color;
            s.hv = [(2, 2), (1, 1), (1, 1), (2, 2)][..color.comps()].to_vec();
            let e = encode(&s);
            let o = DecodeOptions { scale, ..opts_keep() };
            let ao = ArOpts { dac: DACS[n as usize % 4], strip: n.is_multiple_of(2) };
            let (f, _) = arith_seq(&s, &e, ao);
            check_arith(&f, &e.file, Process::Extended, &o, "scaled sequential");
            let script = random_script(&s, n);
            let (f, _) = arith_prog(&s, &e, &script, ao);
            let d = check_arith(&f, &e.file, Process::Progressive, &o, "scaled progressive");
            // and the reference at the reduced size
            let (want, ch) = scaled_reference(&s, &e, 8 / scale.divisor() as usize, false);
            assert_eq!(d.raster.format().mode.channels(), ch);
            let got = samples(&d.raster, s.precision);
            let tol = if color == Color::Jfif {
                3
            } else if scale == jpeg::Scale::Eighth {
                0
            } else {
                1
            };
            let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).max().unwrap();
            assert!(worst <= tol, "{s:?} {scale:?}: worst difference {worst}");
        }
    }
}

/// The arithmetic-coded file of each process for a spec.
fn arith_file(s: &Spec, kind: u8, seed: u64, o: ArOpts) -> Vec<u8> {
    match kind {
        0 => arith_seq(s, &encode(s), o).0,
        1 => arith_prog(s, &encode(s), &random_script(s, seed), o).0,
        _ => {
            let s = Spec { precision: 2 + (seed % 15) as u8, ..s.clone() };
            let pt = (seed % 4) as u8 % (s.precision - 1);
            arith_lossless(&s, &encode_lossless(&s, 1 + (seed % 7) as u8, pt), o).file
        }
    }
}

#[test]
fn dnl_files_decode_like_their_twins() {
    let samplings: [&[(usize, usize)]; 3] = [&[(1, 1)], &[(2, 1), (1, 1)], &[(1, 2), (1, 1)]];
    let mut k = 0u64;
    for color in [Color::Grey, Color::Jfif, Color::CmykApp14] {
        for smp in samplings {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for restart in [0u16, 2, 5] {
                for interleave in [true, false] {
                    k += 1;
                    let s = Spec {
                        hv: hv.clone(),
                        precision: if k.is_multiple_of(2) { 12 } else { 8 },
                        restart,
                        interleave,
                        seed: k,
                        kind: (k % 3) as u32,
                        ..Spec::new(29 + (k % 5) as usize, 17 + (k % 7) as usize, color)
                    };
                    let sizes = [1 + (k % 50) as usize, 97, 300];
                    for kind in 0..3 {
                        let o = ArOpts { dac: DACS[(k as usize + kind as usize) % 4], strip: k.is_multiple_of(2) };
                        check_dnl_twin(&arith_file(&s, kind, k, o), &opts_keep(), &sizes);
                    }
                }
            }
        }
    }
}

#[test]
fn dnl_problems() {
    // 30 x 20 grey: three rows of blocks (heights 17 to 24)
    let s = Spec { seed: 9, ..Spec::new(30, 20, Color::Grey) };
    let o = ArOpts { dac: Dac::Random(2), strip: true };
    let f = arith_seq(&s, &encode(&s), o).0;
    let twin = jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster.to_bytes();
    let rows_equal = |d: &jpeg::Decoded, n: usize| assert_eq!(d.raster.to_bytes()[..30 * n], twin[..30 * n]);
    let missing = "the frame's height is zero and no DNL marker follows the first scan";
    let same_in_pieces = |g: &[u8], o: &DecodeOptions| {
        for sizes in [vec![1], vec![5, 13], vec![64]] {
            same(&jpeg::decode(g, o), &in_pieces(g, &sizes, o));
        }
    };

    // no DNL marker: an error, or the rows decoded up to the marker
    let g = with_dnl(&f, Dnl::Absent);
    let e = err_of(&g);
    assert_eq!(e.message, missing);
    assert_eq!(e.offset, Some(first_scan(&g).1 as u64));
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec![format!("{missing}; the decoded rows were kept")]);
    assert!(d.raster.height() >= 16 && d.raster.height().is_multiple_of(8), "{}", d.raster.height());
    rows_equal(&d, 16);
    same_in_pieces(&g, &partial());
    same_in_pieces(&g, &DecodeOptions::default());
    // the file ends right after the first scan
    let cut = &g[..first_scan(&g).1];
    let e = err_of(cut);
    assert_eq!((e.message.as_str(), e.offset), (missing, Some(cut.len() as u64)));
    same_in_pieces(cut, &partial());

    // the DNL marker decides how many rows the data holds: every height that needs three rows is exact
    for h in 17..=24 {
        let g = with_dnl(&f, Dnl::Right(h));
        let d = jpeg::decode(&g, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap();
        assert_eq!(d.raster.height(), h as u32);
        rows_equal(&d, (h as usize).min(20));
        same_in_pieces(&g, &DecodeOptions::default());
    }
    // a shorter height leaves the rest of the data unread before the marker: junk (an error when strict)
    let g = with_dnl(&f, Dnl::Right(8));
    let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.height(), 8);
    rows_equal(&d, 8);
    let w = warning_messages(&d);
    assert!(w.len() == 1 && w[0].ends_with("junk bytes before marker 0xFFDC"), "{w:?}");
    same_in_pieces(&g, &DecodeOptions::default());
    // a taller height reads the rows past the data from the zeros the coder supplies at the marker
    let d = jpeg::decode(&with_dnl(&f, Dnl::Right(40)), &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.height(), 40);
    rows_equal(&d, 20);

    // bad DNL segments
    assert_eq!(err_of(&with_dnl(&f, Dnl::Before)).message, "the DNL marker must follow the first scan");
    assert_eq!(err_of(&with_dnl(&f, Dnl::Raw(&[0, 20, 0]))).message, "the DNL segment's length is not 4");
    assert_eq!(err_of(&with_dnl(&f, Dnl::Raw(&[0, 0]))).message, "the DNL marker's height is zero");
    for g in [with_dnl(&f, Dnl::Raw(&[0, 20, 0])), with_dnl(&f, Dnl::Raw(&[0, 0]))] {
        same_in_pieces(&g, &partial());
    }
    // a late DNL: the height was missing where it was due
    let g = with_dnl(&f, Dnl::Late(20));
    assert_eq!(err_of(&g).message, missing);
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(
        warning_messages(&d),
        vec![format!("{missing}; the decoded rows were kept"), "unexpected DNL marker".to_string()]
    );
    rows_equal(&d, 16);
    same_in_pieces(&g, &partial());

    // the rows grow within the limits
    let small = DecodeOptions { limits: Limits { max_height: 16, ..Limits::default() }, ..DecodeOptions::default() };
    let e = jpeg::decode(&with_dnl(&f, Dnl::Right(20)), &small).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);

    // restart intervals of two MCUs (four per row): the marker after the data comes at a row start or mid row
    let s = Spec { restart: 2, seed: 9, ..Spec::new(30, 20, Color::Grey) };
    let g = with_dnl(&arith_seq(&s, &encode(&s), o).0, Dnl::Right(20));
    assert!(jpeg::decode(&g, &DecodeOptions::default()).unwrap().raster.to_bytes() == twin);
    let (start, end) = first_scan(&g);
    let rst: Vec<usize> = (start..end).filter(|&i| g[i] == 0xFF && (0xD0..=0xD7).contains(&g[i + 1])).collect();
    assert_eq!(rst.len(), 5);
    // the data after the fourth marker (MCU 8, the start of the last row) removed: the DNL still asks for three
    // rows, so the next restart marker is missing mid row
    let mut h = g.clone();
    h.drain(rst[3] + 2..end);
    let e = err_of(&h);
    assert_eq!((e.message.as_str(), e.offset), ("the scan data ends early", Some(rst[3] as u64 + 2)));
    let d = jpeg::decode(&h, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec!["the scan data ends early; the damaged blocks were skipped".to_string()]);
    assert_eq!(d.raster.height(), 20);
    rows_equal(&d, 16);
    same_in_pieces(&h, &partial());
    // and without the DNL: the data stops at a row start
    let mut h = with_dnl(&arith_seq(&s, &encode(&s), o).0, Dnl::Absent);
    let (_, end) = first_scan(&h);
    h.drain(rst[3] + 2..end);
    let d = jpeg::decode(&h, &partial()).unwrap();
    assert_eq!(d.raster.height(), 16);
    rows_equal(&d, 16);
    same_in_pieces(&h, &partial());
}

#[test]
fn damaged_progressive_and_lossless_files() {
    // progressive with restart intervals: an interval of the first AC scan lost
    let (s, e) = restart_file();
    let script = std_script(&s);
    let (f, scans) = arith_prog(&s, &e, &script, ArOpts { dac: Dac::Random(8), strip: true });
    let huff = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap().raster;
    assert!(jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster == huff);
    let rst: Vec<usize> =
        (scans[1]..data_end(&f, scans[1])).filter(|&i| f[i] == 0xFF && (0xD0..=0xD7).contains(&f[i + 1])).collect();
    assert!(rst.len() >= 3);
    let mut g = f[..rst[0] + 2].to_vec();
    g.extend(&f[rst[1] + 2..]);
    assert!(err_msg(&g).starts_with("restart marker RST"));
    let po = partial();
    let d = jpeg::decode(&g, &po).unwrap();
    assert!(d.warnings[0].message.ends_with("; the damaged blocks were skipped"));
    for sizes in [vec![1], vec![2, 9], vec![50]] {
        same(&jpeg::decode(&g, &po), &in_pieces(&g, &sizes, &po));
    }
    // cut inside the third scan: the earlier scans stay
    let cut = &f[..scans[2] + 3];
    assert_eq!(err_msg(cut), "the file ends inside the scan data");
    let d = jpeg::decode(cut, &po).unwrap();
    assert!(d.warnings.iter().any(|w| w.message.starts_with("the file ends inside the scan data")));
    same(&jpeg::decode(cut, &po), &in_pieces(cut, &[3, 11], &po));

    // lossless with restart intervals: a lost interval is mid grey, the rest exact
    let s = Spec { restart: 16, seed: 2, ..Spec::new(16, 8, Color::Grey) };
    let le = encode_lossless(&s, 4, 0);
    let a = arith_lossless(&s, &le, ArOpts { dac: Dac::Explicit, strip: false });
    let f = &a.file;
    let rst: Vec<usize> =
        (a.scans[0]..f.len() - 1).filter(|&i| f[i] == 0xFF && (0xD0..=0xD7).contains(&f[i + 1])).collect();
    assert_eq!(rst.len(), 7);
    let mut g = f[..rst[1] + 2].to_vec();
    g.extend(&f[rst[2] + 2..]);
    let d = jpeg::decode(&g, &po).unwrap();
    // interval 2 reads interval 3's data, then the markers disagree: row 3 is skipped
    let px = d.raster.to_bytes();
    for y in [0, 1, 4, 5, 6, 7] {
        for x in 0..16 {
            assert_eq!(px[y * 16 + x] as i32, le.planes[0].0[y * 16 + x], "{x} {y}");
        }
    }
    assert!(px[48..64].iter().all(|&v| v == 128));
    same(&jpeg::decode(&g, &po), &in_pieces(&g, &[1], &po));
}

fn arb_opts(dac: u64, strip: bool, seed: u64) -> ArOpts {
    let dac = match dac {
        0 => Dac::None,
        1 => Dac::Explicit,
        d => Dac::Random(d * 7 + seed),
    };
    ArOpts { dac, strip }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]
    #[test]
    fn random_progressive_files_equal_their_twins(
        w in 1usize..70, h in 1usize..50, ci in 0usize..8, hv_seed: u64, twelve: bool, restart in 0u16..6,
        seed: u64, dac in 0u64..6, strip: bool, sizes in prop::collection::vec(1usize..400, 1..4),
    ) {
        let s = random_case(w, h, ci, hv_seed, twelve, restart, seed);
        let e = encode(&s);
        let script = random_script(&s, seed);
        let (f, _) = arith_prog(&s, &e, &script, arb_opts(dac, strip, seed));
        let o = DecodeOptions::default();
        check_arith(&f, &e.file, Process::Progressive, &o, &format!("{s:?}"));
        same(&jpeg::decode(&f, &o), &in_pieces(&f, &sizes, &o));
    }

    #[test]
    fn random_lossless_files_equal_their_twins(
        w in 1usize..40, h in 1usize..30, ci in 0usize..8, hv_seed: u64, precision in 2u8..17, pred in 1u8..8,
        pt_seed: u8, restart in 0u16..9, seed: u64, dac in 0u64..6, strip: bool,
        sizes in prop::collection::vec(1usize..300, 1..4),
    ) {
        let mut s = random_case(w, h, ci, hv_seed, false, restart, seed);
        s.precision = precision;
        let le = encode_lossless(&s, pred, pt_seed % precision);
        let a = arith_lossless(&s, &le, arb_opts(dac, strip, seed));
        let o = DecodeOptions::default();
        check_arith(&a.file, &le.file, Process::Lossless, &o, &format!("{s:?} {pred}"));
        same(&jpeg::decode(&a.file, &o), &in_pieces(&a.file, &sizes, &o));
    }

    #[test]
    fn random_dnl_files_equal_their_twins(
        w in 1usize..40, h in 1usize..40, ci in 0usize..8, hv_seed: u64, kind in 0u8..3, restart in 0u16..6,
        seed: u64, dac in 0u64..6, strip: bool, sizes in prop::collection::vec(1usize..300, 1..4),
    ) {
        let s = random_case(w, h, ci, hv_seed, seed.is_multiple_of(2), restart, seed);
        check_dnl_twin(&arith_file(&s, kind, seed, arb_opts(dac, strip, seed)), &DecodeOptions::default(), &sizes);
    }

    #[test]
    fn damaged_files_give_the_same_whole_or_in_pieces(
        w in 1usize..40, h in 1usize..40, ci in 0usize..8, hv_seed: u64, kind in 0u8..3, restart in 0u16..4,
        seed: u64, dac in 0u64..6, strip: bool, dnl: bool,
        damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
        cut in prop::option::of(any::<prop::sample::Index>()),
        sizes in prop::collection::vec(1usize..200, 1..4), partial: bool, strict: bool,
    ) {
        let s = random_case(w, h, ci, hv_seed, false, restart, seed);
        let mut f = arith_file(&s, kind, seed, arb_opts(dac, strip, seed));
        if dnl {
            let hgt = jpeg::probe(&f).unwrap().height as u16;
            f = with_dnl(&f, Dnl::Right(hgt));
        }
        for (i, v) in damage {
            let at = i.index(f.len());
            f[at] = v;
        }
        if let Some(c) = cut {
            f.truncate(c.index(f.len() + 1));
        }
        let o = DecodeOptions { allow_partial: partial, strict, ..DecodeOptions::default() };
        let whole = jpeg::decode(&f, &o);
        same(&whole, &in_pieces(&f, &sizes, &o));
        same(&whole, &in_pieces(&f, &[1], &o));
    }
}
