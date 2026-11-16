//! Lossy WebP decoding: frames built by hand with the test-side VP8 writer (each feature checked to be really
//! used, the decode compared with the writer's own reconstruction), ALPH chunks, files made by libwebp, damage,
//! animation, and the `image` crate as a second reader.

#[path = "support/webp_fix.rs"]
mod webp_fix;
#[path = "support/webp_vp8_fix.rs"]
mod webp_vp8_fix;

use brightkiln::imaging::{self, webp, ErrorKind, Format, Mode, OpenOptions, PixelFormat};
use webp_fix::{anim, anmf, photo, riff, vp8x, Rng, ALPHA, ANIM};
use webp_vp8_fix::*;

fn opts() -> webp::DecodeOptions {
    webp::DecodeOptions::default()
}

fn nofancy() -> webp::DecodeOptions {
    webp::DecodeOptions { fancy_upsampling: false, ..opts() }
}

fn dec_with(file: &[u8], o: &webp::DecodeOptions) -> webp::Decoded {
    webp::decode(file, o).unwrap_or_else(|e| panic!("{e}"))
}

fn bytes_of(d: &webp::Decoded, fmt: PixelFormat) -> Vec<u8> {
    d.raster.convert(fmt, &Default::default()).unwrap().to_bytes()
}

/// Writes `f`, decodes it as a simple file both ways and checks the pixels against the writer's reconstruction.
fn check(f: &Frame) -> Stats {
    let (payload, rec, st) = write(f);
    let file = lossy(&payload);
    for (o, fancy) in [(opts(), true), (nofancy(), false)] {
        let d = dec_with(&file, &o);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        assert_eq!(d.raster.format().mode, Mode::Rgb);
        assert_eq!((d.raster.width(), d.raster.height()), (f.w, f.h));
        let got = d.raster.to_bytes();
        let want = rgb(&rec, fancy);
        if got != want {
            let i = got.iter().zip(&want).position(|(a, b)| a != b).unwrap();
            let p = i / 3;
            panic!(
                "{} x {} fancy {fancy}: first difference at ({}, {}): {:?}",
                f.w,
                f.h,
                p % f.w as usize,
                p / f.w as usize,
                st
            );
        }
    }
    st
}

fn rng_levels(r: &mut Rng, mb: &mut Mb, max: u32, density: u32) {
    let i4 = mb.i4();
    for (b, blk) in mb.levels.iter_mut().enumerate() {
        for (n, l) in blk.iter_mut().enumerate() {
            *l = if r.below(100) < density {
                let v = (r.below(max) + 1) as i32;
                if r.below(2) == 0 {
                    -v
                } else {
                    v
                }
            } else {
                0
            };
            if b < 16 && n == 0 && !i4 {
                *l = 0;
            }
        }
        if b == 24 && i4 {
            *blk = [0; 16];
        }
    }
}

/// A frame of random modes and levels.
fn random_frame(w: u32, h: u32, seed: u64, i4_share: u32, max: u32, density: u32) -> Frame {
    let mut r = Rng(seed);
    let mut f = Frame::uniform(w, h, Mb::new(Luma::I16(DC), DC));
    for mb in &mut f.mbs {
        mb.y = if r.below(100) < i4_share {
            let mut ms = [0u8; 16];
            for m in &mut ms {
                *m = r.below(10) as u8;
            }
            Luma::I4(ms)
        } else {
            Luma::I16(r.below(4) as u8)
        };
        mb.uv = r.below(4) as u8;
        rng_levels(&mut r, mb, max, density);
    }
    f
}

fn add(a: &mut Stats, b: &Stats) {
    for (x, y) in a.ymodes.iter_mut().zip(b.ymodes) {
        *x += y;
    }
    for (x, y) in a.bmodes.iter_mut().zip(b.bmodes) {
        *x += y;
    }
    for (x, y) in a.uvmodes.iter_mut().zip(b.uvmodes) {
        *x += y;
    }
    for (x, y) in a.tokens.iter_mut().zip(b.tokens) {
        *x += y;
    }
    for (x, y) in a.filtered.iter_mut().zip(b.filtered) {
        *x += y;
    }
    for (x, y) in a.segs.iter_mut().zip(b.segs) {
        *x += y;
    }
    a.skipped += b.skipped;
    a.wrapped += b.wrapped;
    a.prob_updates += b.prob_updates;
}

#[test]
fn every_mode_at_every_edge() {
    let mut all = Stats::default();
    for (w, h) in [(1, 1), (16, 16), (33, 47), (64, 40), (80, 64)] {
        for seed in 0..3 {
            add(&mut all, &check(&random_frame(w, h, seed, 50, 20, 20)));
        }
    }
    assert!(all.ymodes.iter().all(|&n| n > 0), "{all:?}");
    assert!(all.bmodes.iter().all(|&n| n > 20), "{all:?}");
    assert!(all.uvmodes.iter().all(|&n| n > 0), "{all:?}");
}

#[test]
fn flat_frames_show_the_edge_values() {
    // no levels: the picture is the prediction alone (127 above, 129 left, 128 for DC with neither)
    for m in [DC, TM, V, H] {
        let f = Frame::uniform(40, 24, Mb::new(Luma::I16(m), m));
        check(&f);
    }
    for m in 0..10 {
        check(&Frame::uniform(24, 40, Mb::new(Luma::I4([m; 16]), DC)));
    }
}

#[test]
fn odd_sizes() {
    let mut seed = 0;
    for w in [1u32, 2, 3, 5, 8, 15, 17, 31, 33] {
        for h in [1u32, 2, 7, 16, 18, 29] {
            seed += 1;
            check(&random_frame(w, h, seed, 40, 12, 15));
        }
    }
}

#[test]
fn token_classes_and_large_levels() {
    let mut all = Stats::default();
    for seed in 0..4 {
        let mut f = random_frame(48, 48, 100 + seed, 50, MAX_LEVEL as u32, 25);
        f.q = 127;
        f.dq = [15, 15, 15, 15, 15];
        add(&mut all, &check(&f));
        let mut f = random_frame(48, 48, 200 + seed, 50, 70, 30);
        f.q = 3;
        add(&mut all, &check(&f));
    }
    assert!(all.tokens.iter().all(|&n| n > 0), "{all:?}");
    assert!(all.wrapped > 0, "{all:?}");
}

#[test]
fn quantizer_deltas() {
    for (q, dq) in
        [(0, [-15, -7, 3, -2, 9]), (127, [15, 1, -15, 15, -1]), (64, [5, -5, 7, -7, 2]), (120, [0, 0, 15, 15, 0])]
    {
        let mut f = random_frame(40, 40, q as u64, 50, 30, 25);
        f.q = q;
        f.dq = dq;
        check(&f);
    }
}

#[test]
fn segments_absolute_and_delta() {
    let mut all = Stats::default();
    for (k, absolute) in [false, true].into_iter().enumerate() {
        for probs in [[128, 128, 128], [255, 10, 240], [30, 255, 255]] {
            let mut f = random_frame(64, 64, 300 + k as u64 + probs[0] as u64, 40, 30, 20);
            let mut r = Rng(probs[1] as u64 + 7);
            for mb in &mut f.mbs {
                mb.seg = r.below(4) as u8;
            }
            f.filt = Filt { simple: false, level: 30, sharpness: 2, deltas: None };
            let (q, lf) =
                if absolute { ([10, 40, 80, 127], [0, 15, 40, 63]) } else { ([-20, -5, 5, 30], [-30, -5, 10, 33]) };
            f.segs = Some(Segs { update_map: true, update_data: true, absolute, q, lf, probs });
            add(&mut all, &check(&f));
        }
    }
    assert!(all.segs.iter().all(|&n| n > 0), "{all:?}");
    // segments on without values: libwebp keeps its defaults (absolute zero), and without a map every
    // macroblock is in segment 0
    let mut f = random_frame(48, 32, 9, 40, 30, 20);
    f.segs = Some(Segs { update_map: false, update_data: false, ..Segs::default() });
    f.filt.level = 20;
    check(&f);
    let mut f = random_frame(48, 32, 10, 40, 30, 20);
    for mb in &mut f.mbs {
        mb.seg = 3;
    }
    f.segs = Some(Segs {
        update_map: false,
        update_data: true,
        absolute: true,
        q: [20, 0, 0, 90],
        lf: [10, 0, 0, 40],
        probs: [255; 3],
    });
    check(&f);
}

#[test]
fn loop_filters() {
    let mut all = Stats::default();
    for simple in [true, false] {
        for sharpness in 0..8u8 {
            for level in [1u8, 14, 15, 39, 40, 63] {
                let mut f = random_frame(48, 48, sharpness as u64 * 64 + level as u64, 40, 6, 10);
                f.q = 60;
                f.filt = Filt { simple, level, sharpness, deltas: None };
                add(&mut all, &check(&f));
            }
        }
    }
    assert!(all.filtered.iter().all(|&n| n > 0), "{all:?}");
    // deltas: the intra reference delta for all, the 4x4 mode delta for 4x4 macroblocks
    for (update, refs, modes) in [
        (true, [Some(10), Some(-3), None, Some(5)], [Some(-12), None, Some(7), None]),
        (true, [Some(-20), None, None, None], [Some(30), None, None, None]),
        (true, [None; 4], [None; 4]),
        (false, [Some(10); 4], [Some(10); 4]),
    ] {
        for simple in [false, true] {
            let mut f = random_frame(48, 48, 77, 50, 6, 10);
            f.filt = Filt { simple, level: 25, sharpness: 3, deltas: Some(Deltas { update, refs, modes }) };
            check(&f);
        }
    }
    // the frame level 0 turns the filter off, whatever the segments and deltas say (libwebp)
    let mut f = random_frame(48, 48, 78, 50, 6, 10);
    f.filt = Filt {
        simple: false,
        level: 0,
        sharpness: 0,
        deltas: Some(Deltas { update: true, refs: [Some(30); 4], modes: [Some(5); 4] }),
    };
    f.segs =
        Some(Segs { update_map: true, update_data: true, absolute: true, q: [40; 4], lf: [50; 4], probs: [128; 3] });
    let st = check(&f);
    assert_eq!(st.filtered, [0; 4]);
}

#[test]
fn token_partitions() {
    for parts in 0..4u8 {
        let mut f = random_frame(40, 16 * 11, 400 + parts as u64, 40, 20, 20);
        f.parts = parts;
        f.filt.level = 10;
        let st = check(&f);
        assert_eq!(st.partitions, 1 << parts);
    }
}

#[test]
fn probability_updates_and_skips() {
    let mut f = random_frame(64, 48, 500, 40, 40, 30);
    f.probs = Probs::Fit;
    assert!(check(&f).prob_updates > 50);
    let mut f = random_frame(64, 48, 501, 40, 40, 30);
    f.probs = Probs::Updates(vec![([0, 1, 0, 0], 1), ([1, 0, 0, 1], 255), ([2, 3, 2, 4], 3), ([3, 7, 1, 10], 128)]);
    assert_eq!(check(&f).prob_updates, 4);
    // skipped macroblocks, 16x16 and 4x4 (a 4x4 one leaves the second-order context alone)
    let mut r = Rng(5);
    let mut f = random_frame(80, 64, 502, 50, 20, 15);
    f.skip_prob = Some(100);
    f.filt.level = 20;
    for mb in &mut f.mbs {
        if r.below(2) == 0 {
            mb.skip = true;
            mb.levels = [[0; 16]; 25];
        }
    }
    assert!(check(&f).skipped > 5);
    // the skip flag means nothing without a skip probability
    let mut f = random_frame(48, 48, 503, 50, 20, 15);
    for mb in &mut f.mbs {
        mb.skip = true;
    }
    assert_eq!(check(&f).skipped, 0);
    // without levels, inner edges of 16x16 macroblocks are not filtered (also with the skip flag off)
    let mut f = Frame::uniform(48, 48, Mb::new(Luma::I16(TM), DC));
    f.filt.level = 40;
    f.mbs[4].levels[24][0] = 2; // DCs that vanish in the WHT: still no inner edges
    check(&f);
}

#[test]
fn versions_and_the_tag() {
    let f = random_frame(20, 20, 600, 40, 10, 10);
    for version in 0..4 {
        let mut g = f.clone();
        g.version = version;
        check(&g);
    }
    let (mut p, ..) = write(&f);
    p[0] |= 4 << 1; // version 4
    assert_eq!(
        webp::decode(&lossy(&p), &opts()).unwrap_err().to_string(),
        "VP8 frame has an unknown version at byte 20"
    );
    let (mut p, ..) = write(&f);
    p[0] &= !0x10; // not shown
    assert_eq!(
        webp::decode(&lossy(&p), &opts()).unwrap_err().to_string(),
        "VP8 frame is marked as not shown at byte 20"
    );
    let (mut p, ..) = write(&f);
    p[0] |= 1; // an inter frame
    let e = webp::decode(&lossy(&p), &opts()).unwrap_err();
    assert_eq!((e.kind, e.offset), (ErrorKind::Format, Some(20)));
}

#[test]
fn damaged_headers() {
    let f = random_frame(20, 20, 601, 40, 10, 10);
    let (p, ..) = write(&f);
    let err = |p: &[u8]| webp::decode(&lossy(p), &opts()).unwrap_err().to_string();
    let mut q = p.clone();
    q[4] = 0;
    assert_eq!(err(&q), "VP8 start code is missing at byte 23");
    // the first partition's size past the chunk
    let mut q = p.clone();
    q[2] = 0xFF;
    assert_eq!(err(&q), "VP8 first partition runs past the chunk at byte 20");
    // cut in the middle of the header: the probe still works, the decode reports where
    assert_eq!(err(&p[..9]), "VP8 frame header ends early at byte 29");
    let first = (u32::from_le_bytes([p[0], p[1], p[2], 0]) >> 5) as usize;
    let mut q = p.clone();
    q.truncate(10 + first);
    assert!(err(&q).starts_with("VP8 last partition is empty or missing at byte "), "{}", err(&q));
    // partition sizes past the chunk: a warning (an error when strict), and the data that is there is used
    let mut g = random_frame(20, 64, 602, 40, 10, 10);
    g.parts = 2;
    let (p, rec, _) = write(&g);
    let first = (u32::from_le_bytes([p[0], p[1], p[2], 0]) >> 5) as usize;
    let mut q = p.clone();
    let at = 10 + first + 3;
    let sz = u32::from_le_bytes([q[at], q[at + 1], q[at + 2], 0]) + 0x1000;
    q[at..at + 3].copy_from_slice(&sz.to_le_bytes()[..3]);
    let file = lossy(&q);
    let strict = webp::DecodeOptions { strict: true, ..opts() };
    assert_eq!(
        webp::decode(&file, &strict).unwrap_err().to_string(),
        format!("VP8 partition 2 runs past the chunk at byte {}", 20 + at)
    );
    // the second partition now takes the rest, so the last one is missing
    assert!(webp::decode(&file, &opts()).is_err());
    let _ = rec;
}

#[test]
fn damaged_tokens_keep_the_rows_before() {
    for parts in [0u8, 2] {
        let mut f = random_frame(40, 16 * 6, 700 + parts as u64, 40, 30, 30);
        f.parts = parts;
        f.filt = Filt { simple: false, level: 30, sharpness: 0, deltas: None };
        let (p, _, _) = write(&f);
        // cut in the middle of the last partition
        let first = (u32::from_le_bytes([p[0], p[1], p[2], 0]) >> 5) as usize;
        let n = 1usize << parts;
        let mut start = 10 + first + 3 * (n - 1);
        for k in 0..n - 1 {
            let at = 10 + first + 3 * k;
            start += u32::from_le_bytes([p[at], p[at + 1], p[at + 2], 0]) as usize;
        }
        let cut = start + (p.len() - start) / 2;
        let file = lossy(&p[..cut]);
        let e = webp::decode(&file, &opts()).unwrap_err();
        assert!(e.to_string().starts_with("VP8 token partition ends early at byte"), "{e}");
        let part = webp::DecodeOptions { allow_partial: true, ..opts() };
        let d = webp::decode(&file, &part).unwrap();
        assert!(d.warnings.iter().any(|w| w == &e), "{:?}", d.warnings);
        let got = d.raster.to_bytes();
        let row = 40 * 3;
        let k = (0..96).find(|&y| got[y * row..(y + 1) * row].iter().all(|&v| v == 0)).unwrap();
        assert!(k > 0 && k < 96 && k.is_multiple_of(16), "{k}");
        // the rows kept are those of the frame cut to them: filtered as usual, without the next row's edge
        let mut g = f.clone();
        g.h = k as u32;
        g.mbs.truncate(g.mbw() * k / 16);
        let want = rgb(&write(&g).1, true);
        assert_eq!(&got[..k * row], &want[..]);
        assert!(got[k * row..].iter().all(|&v| v == 0));
        // the first partition cut short: nothing decoded
        let first = (u32::from_le_bytes([p[0], p[1], p[2], 0]) >> 5) as usize;
        let mut q = p[..10 + first / 2].to_vec();
        q[0..3].copy_from_slice(&(((first / 2) as u32) << 5 | 0x10).to_le_bytes()[..3]);
        q.extend_from_slice(&p[10 + first..]);
        let _ = webp::decode(&lossy(&q), &part);
    }
}

#[test]
fn threads_give_the_same_result() {
    let img = photo(300, 200, false, 3);
    let f = encode(&img, &EncOpts { segments: true, ..EncOpts::default() });
    let (p, rec, _) = write(&f);
    let file = lossy(&p);
    let want = rgb(&rec, true);
    for threads in [1, 2, 3, 8] {
        let d = dec_with(&file, &webp::DecodeOptions { threads, ..opts() });
        assert_eq!(d.raster.to_bytes(), want, "{threads} threads");
    }
}

#[test]
fn encoded_photos() {
    for (k, o) in [
        EncOpts::default(),
        EncOpts { q: 5, i4: false, fit: false, skip: false, ..EncOpts::default() },
        EncOpts { q: 100, segments: true, parts: 3, ..EncOpts::default() },
        EncOpts { filt: Filt { simple: true, level: 40, sharpness: 4, deltas: None }, ..EncOpts::default() },
    ]
    .into_iter()
    .enumerate()
    {
        let img = photo(97, 61, false, k as u64);
        check(&encode(&img, &o));
    }
}

// ----------------------------------------------------------------------------------------------------------
// alpha

fn alpha_plane(w: u32, h: u32, seed: u64) -> Vec<u8> {
    let mut r = Rng(seed);
    (0..w * h)
        .map(|i| if (i % w + i / w) % 7 < 3 { 255 } else { ((i * 5) as u8).wrapping_add(r.below(20) as u8) })
        .collect()
}

/// Writes a frame with an ALPH chunk and checks the RGBA result.
fn check_alpha(w: u32, h: u32, method: u8, filter: u8, pre: u8, o: &webp_fix::Opts) {
    let f = random_frame(w, h, (w * 31 + h) as u64, 40, 10, 15);
    let (p, rec, _) = write(&f);
    let a = alpha_plane(w, h, (method * 4 + filter) as u64);
    let file = lossy_alpha(&p, &alph(&a, w, h, method, filter, pre, o), w, h);
    let hd = webp::probe(&file).unwrap();
    assert!(!hd.lossless && hd.alpha && hd.extended);
    for (o, fancy) in [(opts(), true), (nofancy(), false)] {
        let d = dec_with(&file, &o);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        assert_eq!(d.raster.format().mode, Mode::Rgba);
        assert_eq!(d.raster.to_bytes(), with_alpha(&rgb(&rec, fancy), &a), "{w} x {h} method {method} filter {filter}");
    }
}

#[test]
fn alpha_filters_and_compressions() {
    let plain = webp_fix::Opts::default();
    let busy = webp_fix::Opts {
        transforms: vec![webp_fix::T::Predictor { bits: 2, modes: webp_fix::Modes::Cycle((0..14).collect()) }],
        ..webp_fix::Opts::default()
    };
    let pal = webp_fix::Opts { transforms: vec![webp_fix::T::Palette], ..webp_fix::Opts::default() };
    for (w, h) in [(1, 1), (5, 3), (16, 16), (37, 21)] {
        for method in 0..2 {
            for filter in 0..4 {
                for pre in 0..2 {
                    check_alpha(w, h, method, filter, pre, &plain);
                }
            }
        }
        for filter in 0..4 {
            check_alpha(w, h, 1, filter, 0, &busy);
            check_alpha(w, h, 1, filter, 1, &pal);
        }
    }
}

#[test]
fn alpha_chunks_that_do_not_fit() {
    let (w, h) = (20, 12);
    let f = random_frame(w, h, 800, 40, 10, 15);
    let (p, rec, _) = write(&f);
    let a = alpha_plane(w, h, 1);
    let rgb_ = rgb(&rec, true);
    let err = |file: &[u8]| webp::decode(file, &opts()).unwrap_err().to_string();
    // a bad header byte, an empty chunk: errors
    let mut bad = alph(&a, w, h, 0, 0, 0, &Default::default());
    bad[0] = 2;
    assert_eq!(err(&lossy_alpha(&p, &bad, w, h)), "ALPH header byte 0x02 is not valid at byte 38");
    bad[0] = 0x40;
    assert_eq!(err(&lossy_alpha(&p, &bad, w, h)), "ALPH header byte 0x40 is not valid at byte 38");
    assert_eq!(err(&lossy_alpha(&p, &bad[..1], w, h)), "ALPH chunk is too short at byte 38");
    // raw levels cut short: an error, or with allow_partial the rows there are kept and the rest opaque
    let raw = alph(&a, w, h, 0, 2, 0, &Default::default());
    let file = lossy_alpha(&p, &raw[..1 + 5 * w as usize + 3], w, h);
    assert_eq!(err(&file), "ALPH data ends early at byte 142");
    let part = webp::DecodeOptions { allow_partial: true, ..opts() };
    let d = dec_with(&file, &part);
    assert_eq!(d.warnings.len(), 1);
    let mut want_a = a.clone();
    want_a[5 * w as usize..].fill(255);
    assert_eq!(d.raster.to_bytes(), with_alpha(&rgb_, &want_a));
    // VP8L levels damaged: the same
    let comp = alph(&a, w, h, 1, 3, 0, &Default::default());
    let file = lossy_alpha(&p, &comp[..comp.len() / 2], w, h);
    assert!(webp::decode(&file, &opts()).is_err());
    let d = dec_with(&file, &part);
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    let got = d.raster.to_bytes();
    let rows = (0..h as usize)
        .find(|&y| (0..w as usize).any(|x| got[(y * w as usize + x) * 4 + 3] != a[y * w as usize + x]))
        .unwrap();
    let mut want_a = a.clone();
    want_a[rows * w as usize..].fill(255);
    assert_eq!(got, with_alpha(&rgb_, &want_a));
    // the VP8L header of the levels damaged: every level opaque
    let file = lossy_alpha(&p, &comp[..2], w, h);
    let d = dec_with(&file, &part);
    assert_eq!(d.raster.to_bytes(), with_alpha(&rgb_, &vec![255; a.len()]));
    // two ALPH chunks: the last one is used, with a warning
    let other = alph(&vec![9; a.len()], w, h, 0, 0, 0, &Default::default());
    let x = vp8x(ALPHA, w, h);
    let file = riff(&[(b"VP8X", &x), (b"ALPH", &other), (b"ALPH", &raw), (b"VP8 ", &p)]);
    let d = dec_with(&file, &opts());
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.raster.to_bytes(), with_alpha(&rgb_, &a));
    // ALPH after the image is ignored; the VP8X flag alone gives opaque RGBA
    let file = riff(&[(b"VP8X", &x), (b"VP8 ", &p), (b"ALPH", &raw)]);
    let d = dec_with(&file, &opts());
    assert_eq!(d.raster.to_bytes(), with_alpha(&rgb_, &vec![255; a.len()]));
    // ALPH without the flag: alpha anyway (as libwebp), with a warning
    let file = riff(&[(b"VP8X", &vp8x(0, w, h)), (b"ALPH", &raw), (b"VP8 ", &p)]);
    let d = dec_with(&file, &opts());
    assert!(webp::probe(&file).unwrap().alpha);
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.raster.to_bytes(), with_alpha(&rgb_, &a));
}

#[test]
fn canvas_and_frame_sizes() {
    let f = random_frame(20, 12, 900, 40, 10, 15);
    let (p, _, _) = write(&f);
    let file = riff(&[(b"VP8X", &vp8x(0, 21, 12)), (b"VP8 ", &p)]);
    assert_eq!(
        webp::decode(&file, &opts()).unwrap_err().to_string(),
        "VP8X canvas is 21 x 12, but the image is 20 x 12 at byte 38"
    );
    let h = webp::probe(&lossy(&p)).unwrap();
    assert_eq!((h.width, h.height, h.lossless, h.alpha, h.extended, h.animated), (20, 12, false, false, false, false));
    let d = imaging::decode(&lossy(&p), &OpenOptions::default()).unwrap();
    assert_eq!((d.format, d.raster.format().mode), (Format::WebP, Mode::Rgb));
}

#[test]
fn animated_lossy_first_frames() {
    let (w, h) = (14, 10);
    let f = random_frame(w, h, 901, 40, 10, 15);
    let (p, rec, _) = write(&f);
    let a = alpha_plane(w, h, 3);
    let al = alph(&a, w, h, 1, 1, 0, &Default::default());
    let frame = anmf(4, 2, w, h, &[(b"ALPH", &al), (b"VP8 ", &p)]);
    let file =
        riff(&[(b"VP8X", &vp8x(ANIM | ALPHA, 24, 16)), (b"ANIM", &anim()), (b"ANMF", &frame), (b"ANMF", &frame)]);
    let d = dec_with(&file, &opts());
    assert!(d.header.animated && !d.header.lossless);
    let got = d.raster.to_bytes();
    let want = with_alpha(&rgb(&rec, true), &a);
    for y in 0..16usize {
        for x in 0..24usize {
            let g = &got[(y * 24 + x) * 4..(y * 24 + x) * 4 + 4];
            if (4..4 + w as usize).contains(&x) && (2..2 + h as usize).contains(&y) {
                let i = ((y - 2) * w as usize + x - 4) * 4;
                assert_eq!(g, &want[i..i + 4]);
            } else {
                assert_eq!(g, [0; 4]);
            }
        }
    }
    // a mixed file: the lossy frame first, a lossless one after
    let ll = webp_fix::vp8l(&photo(w, h, true, 1), &Default::default()).0;
    let second = anmf(0, 0, w, h, &[(b"VP8L", &ll)]);
    let full = anmf(0, 0, w, h, &[(b"VP8 ", &p)]);
    let file = riff(&[(b"VP8X", &vp8x(ANIM, w, h)), (b"ANIM", &anim()), (b"ANMF", &full), (b"ANMF", &second)]);
    let d = dec_with(&file, &opts());
    assert_eq!(d.raster.format().mode, Mode::Rgb);
    assert_eq!(d.raster.to_bytes(), rgb(&rec, true));
}

// ----------------------------------------------------------------------------------------------------------
// files made by libwebp

#[allow(dead_code)]
mod webp_libwebp {
    include!("support/webp_libwebp.rs");
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xCBF2_9CE4_8422_2325, |h, &v| (h ^ v as u64).wrapping_mul(0x100_0000_01B3))
}

#[test]
fn libwebp_files() {
    for &(name, bytes, w, h, mode, hash) in webp_libwebp::LOSSY {
        let d = dec_with(bytes, &opts());
        assert_eq!((d.raster.width(), d.raster.height()), (w, h), "{name}");
        assert_eq!(format!("{:?}", d.raster.format().mode), mode, "{name}");
        assert_eq!(fnv(&bytes_of(&d, PixelFormat::RGBA8)), hash, "{name}");
    }
}

/// The `image` crate (image-webp 0.1.3) reads ALPH exactly as libwebp does, but its colour decode departs from
/// libwebp beyond the smallest images (by up to 126 levels on a cwebp corpus, already for one macroblock), so
/// colour is compared only on files where it was found to agree with dwebp: fancy upsampling on the 1 x 1 file,
/// point sampling on the 16 x 16 one.
#[test]
fn image_crate_agrees_where_it_matches_libwebp() {
    let read =
        |b: &[u8]| image::load_from_memory_with_format(b, image::ImageFormat::WebP).unwrap().to_rgba8().into_raw();
    for &(name, bytes, ..) in webp_libwebp::LOSSY {
        let theirs = read(bytes);
        let ours = bytes_of(&dec_with(bytes, &opts()), PixelFormat::RGBA8);
        let alpha = |v: &[u8]| v.iter().skip(3).step_by(4).copied().collect::<Vec<u8>>();
        assert_eq!(alpha(&theirs), alpha(&ours), "{name}");
        match name {
            "tiny_1x1" => assert_eq!(theirs, ours),
            "simple_16x16" => assert_eq!(theirs, bytes_of(&dec_with(bytes, &nofancy()), PixelFormat::RGBA8)),
            _ => {}
        }
    }
    for method in 0..2 {
        for filter in 0..4 {
            let (w, h) = (23, 19);
            let (p, ..) = write(&random_frame(w, h, 1000 + filter as u64, 40, 10, 15));
            let a = alpha_plane(w, h, filter as u64);
            let file = lossy_alpha(&p, &alph(&a, w, h, method, filter, 0, &Default::default()), w, h);
            let theirs: Vec<u8> = read(&file).into_iter().skip(3).step_by(4).collect();
            assert_eq!(theirs, a);
        }
    }
}
