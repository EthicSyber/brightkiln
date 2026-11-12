//! JPEG decoding: every sampling, colour and precision against a float reference; pieces against whole files;
//! metadata; damage; structural errors and warnings; lossless files decoded exactly; heights set by DNL markers;
//! scaled output. Files come from a test-side writer.
#![allow(clippy::needless_range_loop)]

use brightkiln::imaging::jpeg::{self, CmykOutput, DecodeOptions, JpegColor, JpegDecoder, Process, Scale, Upsampling};
use brightkiln::imaging::{
    Density, DensityUnit, Depth, ErrorKind, ImagingError, Limits, Mode, Orientation, PixelFormat, Raster,
};
use proptest::prelude::*;

const ZZ: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54,
    47, 55, 62, 63,
];

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

fn cos_table() -> [[f64; 8]; 8] {
    let mut t = [[0.0; 8]; 8];
    for x in 0..8 {
        for u in 0..8 {
            let c = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
            t[x][u] = c / 2.0 * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos();
        }
    }
    t
}

/// Forward DCT of a block (natural order in and out), separable.
fn fdct(px: &[f64; 64], c: &[[f64; 8]; 8]) -> [f64; 64] {
    let mut tmp = [0.0; 64];
    for y in 0..8 {
        for u in 0..8 {
            tmp[y * 8 + u] = (0..8).map(|x| px[y * 8 + x] * c[x][u]).sum();
        }
    }
    let mut out = [0.0; 64];
    for v in 0..8 {
        for u in 0..8 {
            out[v * 8 + u] = (0..8).map(|y| tmp[y * 8 + u] * c[y][v]).sum();
        }
    }
    out
}

/// Inverse DCT in floats (the reference).
fn idct(coef: &[f64; 64], c: &[[f64; 8]; 8]) -> [f64; 64] {
    let mut tmp = [0.0; 64];
    for v in 0..8 {
        for x in 0..8 {
            tmp[v * 8 + x] = (0..8).map(|u| coef[v * 8 + u] * c[x][u]).sum();
        }
    }
    let mut out = [0.0; 64];
    for y in 0..8 {
        for x in 0..8 {
            out[y * 8 + x] = (0..8).map(|v| tmp[v * 8 + x] * c[y][v]).sum();
        }
    }
    out
}

// ---------------------------------------------------------------- the writer

#[derive(Clone, Copy, Debug, PartialEq)]
enum Color {
    Grey,
    /// YCbCr marked by a JFIF segment.
    Jfif,
    /// YCbCr with no marking (ids 1, 2, 3).
    Plain,
    /// RGB by component ids.
    RgbIds,
    /// RGB by an APP14 transform 0.
    RgbApp14,
    /// CMYK stored inverted, APP14 transform 0.
    CmykApp14,
    /// CMYK stored as ink, no APP14.
    CmykPlain,
    /// YCCK, APP14 transform 2.
    Ycck,
}

impl Color {
    fn comps(self) -> usize {
        match self {
            Color::Grey => 1,
            Color::CmykApp14 | Color::CmykPlain | Color::Ycck => 4,
            _ => 3,
        }
    }
}

#[derive(Clone, Debug)]
struct Spec {
    w: usize,
    h: usize,
    precision: u8,
    color: Color,
    /// Sampling factors per component.
    hv: Vec<(usize, usize)>,
    interleave: bool,
    restart: u16,
    quality: u32,
    /// The standard tables instead of optimal ones (8-bit only).
    std_tables: bool,
    /// Leave out every DHT segment (with `std_tables`).
    no_dht: bool,
    /// Extra segments written after SOI.
    pre: Vec<(u8, Vec<u8>)>,
    seed: u64,
    kind: u32,
}

impl Spec {
    fn new(w: usize, h: usize, color: Color) -> Spec {
        Spec {
            w,
            h,
            precision: 8,
            color,
            hv: vec![(1, 1); color.comps()],
            interleave: true,
            restart: 0,
            quality: 50,
            std_tables: false,
            no_dht: false,
            pre: Vec::new(),
            seed: 1,
            kind: 0,
        }
    }
}

struct Geo {
    hmax: usize,
    vmax: usize,
    mcux: usize,
    mcuy: usize,
    /// Per component: cw, ch, bw, bh.
    c: Vec<(usize, usize, usize, usize)>,
}

fn geo(s: &Spec) -> Geo {
    let hmax = s.hv.iter().map(|c| c.0).max().unwrap();
    let vmax = s.hv.iter().map(|c| c.1).max().unwrap();
    let mcux = s.w.div_ceil(8 * hmax);
    let mcuy = s.h.div_ceil(8 * vmax);
    let c =
        s.hv.iter().map(|&(h, v)| ((s.w * h).div_ceil(hmax), (s.h * v).div_ceil(vmax), mcux * h, mcuy * v)).collect();
    Geo { hmax, vmax, mcux, mcuy, c }
}

/// Sample planes at each component's own size.
fn planes(s: &Spec, g: &Geo) -> Vec<Vec<i32>> {
    let maxv = (1i32 << s.precision) - 1;
    let mut r = Lcg(s.seed);
    g.c.iter()
        .enumerate()
        .map(|(ci, &(cw, ch, _, _))| {
            let (a, b, c) = (r.below(9) as i32 + 1, r.below(9) as i32 + 1, r.below(maxv as u32) as i32);
            let mut p = vec![0; cw * ch];
            for y in 0..ch {
                for x in 0..cw {
                    let smooth = (c + (x as i32 * a + y as i32 * b) * (maxv / 64 + 1) + ci as i32 * 40) % (maxv + 1);
                    p[y * cw + x] = match s.kind % 3 {
                        0 => smooth,
                        1 => r.below(maxv as u32 + 1) as i32,
                        _ => (smooth + r.below(maxv as u32 / 8 + 1) as i32).min(maxv),
                    };
                }
            }
            p
        })
        .collect()
}

fn qtable(s: &Spec, t: usize) -> [u16; 64] {
    let mut q = [0u16; 64];
    let max = if s.precision == 8 { 255 } else { 4095 };
    for v in 0..8 {
        for u in 0..8 {
            let base = 4 + 2 * (u + v) as u32 + t as u32 * 3;
            q[v * 8 + u] = (base * s.quality / 50).clamp(1, max) as u16;
        }
    }
    q
}

/// One coded symbol: (table, is AC, symbol, extra bits, extra length).
type Sym = (usize, bool, u8, u32, u32);

struct Enc {
    file: Vec<u8>,
    /// Quantized coefficients per component (natural order, bw * bh blocks).
    coef: Vec<Vec<i32>>,
    q: Vec<[u16; 64]>,
    /// Where each scan's entropy-coded data starts.
    scans: Vec<usize>,
}

struct BitW {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl BitW {
    fn put(&mut self, v: u32, len: u32) {
        for i in (0..len).rev() {
            self.acc = self.acc << 1 | (v >> i & 1);
            self.n += 1;
            if self.n == 8 {
                self.byte(self.acc as u8);
                self.acc = 0;
                self.n = 0;
            }
        }
    }
    fn byte(&mut self, b: u8) {
        self.out.push(b);
        if b == 0xFF {
            self.out.push(0);
        }
    }
    fn flush(&mut self) {
        while self.n != 0 {
            self.put(1, 1);
        }
    }
}

/// Optimal code lengths limited to 16 bits by package-merge, with a dummy symbol of weight zero taking the
/// all-ones code: returns (counts, symbols) for a DHT segment.
fn build_table(freq: &[u64; 256]) -> ([u8; 16], Vec<u8>) {
    let mut items: Vec<(u64, u16)> =
        (0..256u16).filter(|&s| freq[s as usize] > 0).map(|s| (freq[s as usize], s)).collect();
    if items.is_empty() {
        items.push((1, 0));
    }
    items.push((0, 256));
    items.sort();
    let n = items.len();
    let leaves: Vec<(u64, Vec<u16>)> = items
        .iter()
        .enumerate()
        .map(|(i, &(w, _))| {
            let mut c = vec![0u16; n];
            c[i] = 1;
            (w, c)
        })
        .collect();
    let mut list = leaves.clone();
    for _ in 1..16 {
        let mut packs = Vec::new();
        for pair in list.chunks(2) {
            if pair.len() == 2 {
                let c: Vec<u16> = pair[0].1.iter().zip(&pair[1].1).map(|(a, b)| a + b).collect();
                packs.push((pair[0].0 + pair[1].0, c));
            }
        }
        let mut merged = leaves.clone();
        merged.extend(packs);
        merged.sort_by_key(|p| p.0);
        list = merged;
    }
    let mut len = vec![0u16; n];
    for p in list.iter().take(2 * n - 2) {
        for (l, c) in len.iter_mut().zip(&p.1) {
            *l += c;
        }
    }
    let mut syms: Vec<(u16, u16)> = items.iter().zip(&len).map(|(&(_, s), &l)| (l, s)).collect();
    syms.sort();
    let mut counts = [0u8; 16];
    let mut vals = Vec::new();
    for &(l, s) in &syms {
        if s != 256 {
            counts[l as usize - 1] += 1;
            vals.push(s as u8);
        }
    }
    (counts, vals)
}

/// The standard tables of the JPEG specification's annex K (as the decoder holds them).
fn std_table(ac: bool, id: usize) -> ([u8; 16], Vec<u8>) {
    let first: &[u8] = match (ac, id) {
        (false, _) => {
            return (
                if id == 0 {
                    [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0]
                } else {
                    [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0]
                },
                (0..12).collect(),
            )
        }
        (true, 0) => &[
            0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71,
            0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72,
            0x82,
        ],
        (true, _) => &[
            0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22,
            0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1,
            0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1,
        ],
    };
    let counts = if id == 0 {
        [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D]
    } else {
        [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77]
    };
    let mut v = first.to_vec();
    let mut all: Vec<u8> = vec![0x00, 0xF0];
    for r in 0..16u8 {
        for s in 1..=10u8 {
            all.push(r << 4 | s);
        }
    }
    all.sort_unstable();
    v.extend(all.into_iter().filter(|s| !first.contains(s)));
    (counts, v)
}

fn codes(counts: &[u8; 16], vals: &[u8]) -> Vec<(u32, u32)> {
    let mut map = vec![(0u32, 0u32); 256];
    let (mut code, mut k) = (0u32, 0usize);
    for len in 1..=16u32 {
        for _ in 0..counts[len as usize - 1] {
            map[vals[k] as usize] = (code, len);
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    map
}

fn size_of(v: i32) -> u32 {
    32 - v.unsigned_abs().leading_zeros()
}

fn bits_of(v: i32, s: u32) -> u32 {
    if v >= 0 {
        v as u32
    } else {
        (v - 1) as u32 & ((1 << s) - 1)
    }
}

/// Symbols of one block: (table is AC, symbol, extra bits, extra length).
fn block_syms(b: &[i32], pred: &mut i32, out: &mut Vec<(bool, u8, u32, u32)>) {
    let diff = b[0] - *pred;
    *pred = b[0];
    let s = size_of(diff);
    out.push((false, s as u8, bits_of(diff, s), s));
    let mut run = 0;
    for k in 1..64 {
        let v = b[ZZ[k]];
        if v == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            out.push((true, 0xF0, 0, 0));
            run -= 16;
        }
        let s = size_of(v);
        out.push((true, (run << 4 | s) as u8, bits_of(v, s), s));
        run = 0;
    }
    if run > 0 {
        out.push((true, 0, 0, 0));
    }
}

fn seg(f: &mut Vec<u8>, m: u8, body: &[u8]) {
    f.extend([0xFF, m]);
    f.extend(((body.len() + 2) as u16).to_be_bytes());
    f.extend(body);
}

fn app14(t: u8) -> (u8, Vec<u8>) {
    (0xEE, [b"Adobe".as_slice(), &[0, 100, 0, 0, 0, 0, t]].concat())
}

fn jfif(unit: u8, x: u16, y: u16) -> (u8, Vec<u8>) {
    let mut b = b"JFIF\0\x01\x02".to_vec();
    b.push(unit);
    b.extend(x.to_be_bytes());
    b.extend(y.to_be_bytes());
    b.extend([0, 0]);
    (0xE0, b)
}

fn encode(s: &Spec) -> Enc {
    let g = geo(s);
    let pl = planes(s, &g);
    let ct = cos_table();
    let center = 1 << (s.precision - 1);
    let lim = if s.precision == 8 { 2047 } else { 32767 };
    let nt = if s.color.comps() == 1 { 1 } else { 2 };
    let qs: Vec<[u16; 64]> = (0..nt).map(|t| qtable(s, t)).collect();
    let tq = |ci: usize| if ci == 0 { 0 } else { nt - 1 };
    let mut coef = Vec::new();
    for (ci, &(cw, ch, bw, bh)) in g.c.iter().enumerate() {
        let q = qs[tq(ci)];
        let mut cc = vec![0i32; bw * bh * 64];
        for by in 0..bh {
            for bx in 0..bw {
                let mut px = [0.0; 64];
                for y in 0..8 {
                    for x in 0..8 {
                        let (sx, sy) = ((bx * 8 + x).min(cw - 1), (by * 8 + y).min(ch - 1));
                        px[y * 8 + x] = (pl[ci][sy * cw + sx] - center) as f64;
                    }
                }
                let f = fdct(&px, &ct);
                for i in 0..64 {
                    cc[(by * bw + bx) * 64 + i] = ((f[i] / q[i] as f64).round() as i32).clamp(-lim, lim);
                }
            }
        }
        coef.push(cc);
    }
    let ids: Vec<u8> = match s.color {
        Color::RgbIds => b"RGB".to_vec(),
        _ => (1..=s.color.comps() as u8).collect(),
    };
    let mut f = vec![0xFF, 0xD8];
    match s.color {
        Color::Jfif => {
            let (m, b) = jfif(1, 72, 72);
            seg(&mut f, m, &b);
        }
        Color::RgbApp14 | Color::CmykApp14 => {
            let (m, b) = app14(0);
            seg(&mut f, m, &b);
        }
        Color::Ycck => {
            let (m, b) = app14(2);
            seg(&mut f, m, &b);
        }
        _ => {}
    }
    for (m, b) in &s.pre {
        seg(&mut f, *m, b);
    }
    for (t, q) in qs.iter().enumerate() {
        let wide = q.iter().any(|&v| v > 255);
        let mut b = vec![(wide as u8) << 4 | t as u8];
        for k in 0..64 {
            if wide {
                b.extend(q[ZZ[k]].to_be_bytes());
            } else {
                b.push(q[ZZ[k]] as u8);
            }
        }
        seg(&mut f, 0xDB, &b);
    }
    let mut sof = vec![s.precision];
    sof.extend((s.h as u16).to_be_bytes());
    sof.extend((s.w as u16).to_be_bytes());
    sof.push(ids.len() as u8);
    for ci in 0..ids.len() {
        sof.extend([ids[ci], (s.hv[ci].0 << 4 | s.hv[ci].1) as u8, tq(ci) as u8]);
    }
    seg(&mut f, if s.precision == 8 { 0xC0 } else { 0xC1 }, &sof);
    if s.restart > 0 {
        seg(&mut f, 0xDD, &s.restart.to_be_bytes());
    }
    let blocks: usize = s.hv.iter().map(|&(h, v)| h * v).sum();
    let groups: Vec<Vec<usize>> = if s.interleave && ids.len() > 1 && blocks <= 10 {
        vec![(0..ids.len()).collect()]
    } else {
        (0..ids.len()).map(|c| vec![c]).collect()
    };
    let mut scans = Vec::new();
    for grp in groups {
        // the MCUs: lists of (component, block index)
        let mut mcus: Vec<Vec<(usize, usize)>> = Vec::new();
        if grp.len() == 1 {
            let ci = grp[0];
            let (cw, ch, bw, _) = g.c[ci];
            for by in 0..ch.div_ceil(8) {
                for bx in 0..cw.div_ceil(8) {
                    mcus.push(vec![(ci, by * bw + bx)]);
                }
            }
        } else {
            for my in 0..g.mcuy {
                for mx in 0..g.mcux {
                    let mut m = Vec::new();
                    for &ci in &grp {
                        let (h, v) = s.hv[ci];
                        for y in 0..v {
                            for x in 0..h {
                                m.push((ci, (my * v + y) * g.c[ci].2 + mx * h + x));
                            }
                        }
                    }
                    mcus.push(m);
                }
            }
        }
        let ri = s.restart as usize;
        let mut syms: Vec<Vec<Sym>> = Vec::new();
        let mut preds = [0i32; 4];
        let mut freq = [[[0u64; 256]; 2]; 2];
        for (i, m) in mcus.iter().enumerate() {
            if ri > 0 && i.is_multiple_of(ri) {
                preds = [0; 4];
            }
            let mut v = Vec::new();
            for &(ci, bi) in m {
                let mut tmp = Vec::new();
                block_syms(&coef[ci][bi * 64..bi * 64 + 64], &mut preds[ci], &mut tmp);
                for (ac, sym, b, l) in tmp {
                    freq[ac as usize][tq(ci)][sym as usize] += 1;
                    v.push((tq(ci), ac, sym, b, l));
                }
            }
            syms.push(v);
        }
        let mut tabs = vec![vec![(0u32, 0u32); 256]; 4];
        let mut dht = Vec::new();
        for t in 0..nt {
            if !grp.iter().any(|&c| tq(c) == t) {
                continue;
            }
            for ac in [false, true] {
                let (counts, vals) = if s.std_tables { std_table(ac, t) } else { build_table(&freq[ac as usize][t]) };
                tabs[ac as usize * 2 + t] = codes(&counts, &vals);
                dht.push((ac as u8) << 4 | t as u8);
                dht.extend(counts);
                dht.extend(vals);
            }
        }
        if !s.no_dht {
            seg(&mut f, 0xC4, &dht);
        }
        let mut sos = vec![grp.len() as u8];
        for &ci in &grp {
            sos.extend([ids[ci], (tq(ci) << 4 | tq(ci)) as u8]);
        }
        sos.extend([0, 63, 0]);
        seg(&mut f, 0xDA, &sos);
        scans.push(f.len());
        let mut w = BitW { out: Vec::new(), acc: 0, n: 0 };
        for (i, m) in syms.iter().enumerate() {
            if ri > 0 && i > 0 && i.is_multiple_of(ri) {
                w.flush();
                w.out.extend([0xFF, 0xD0 + ((i / ri - 1) % 8) as u8]);
            }
            for &(t, ac, sym, b, l) in m {
                let (c, cl) = tabs[ac as usize * 2 + t][sym as usize];
                assert!(cl > 0, "symbol {sym:#x} has no code");
                w.put(c, cl);
                w.put(b, l);
            }
        }
        w.flush();
        f.extend(w.out);
    }
    f.extend([0xFF, 0xD9]);
    Enc { file: f, coef, q: (0..ids.len()).map(|c| qs[tq(c)]).collect(), scans }
}

// ---------------------------------------------------------------- the reference

fn axis(out: usize, len: usize, f: usize, max: usize) -> Vec<(usize, usize, u32)> {
    let den = 2 * max as i64;
    (0..out)
        .map(|x| {
            let num = (2 * x as i64 + 1) * f as i64 - max as i64;
            let i0 = num.div_euclid(den);
            let last = len as i64 - 1;
            (i0.clamp(0, last) as usize, (i0 + 1).clamp(0, last) as usize, num.rem_euclid(den) as u32)
        })
        .collect()
}

/// The expected samples (channel-interleaved, at the file's precision) by a float inverse DCT, the same rational
/// upsampling and float colour conversion. Four-component files are given as ink.
fn reference(s: &Spec, e: &Enc, nearest: bool) -> (Vec<i32>, usize) {
    let g = geo(s);
    let ct = cos_table();
    let maxv = (1i32 << s.precision) - 1;
    let center = 1 << (s.precision - 1);
    let mut planes = Vec::new();
    for (ci, &(_, _, bw, bh)) in g.c.iter().enumerate() {
        let pw = bw * 8;
        let mut p = vec![0i32; pw * bh * 8];
        for by in 0..bh {
            for bx in 0..bw {
                let mut c = [0.0; 64];
                for i in 0..64 {
                    c[i] = (e.coef[ci][(by * bw + bx) * 64 + i] * e.q[ci][i] as i32) as f64;
                }
                let px = idct(&c, &ct);
                for y in 0..8 {
                    for x in 0..8 {
                        p[(by * 8 + y) * pw + bx * 8 + x] = (px[y * 8 + x].round() as i32 + center).clamp(0, maxv);
                    }
                }
            }
        }
        planes.push(p);
    }
    let planes: Vec<(Vec<i32>, usize)> = planes.into_iter().zip(&g.c).map(|(p, c)| (p, c.2 * 8)).collect();
    compose(s, &g, &planes, nearest)
}

/// Upsampling and colour conversion of component planes (each with its row width), as the decoder does them.
fn compose(s: &Spec, g: &Geo, planes: &[(Vec<i32>, usize)], nearest: bool) -> (Vec<i32>, usize) {
    let maxv = (1i32 << s.precision) - 1;
    let center = 1 << (s.precision - 1);
    let up: Vec<Vec<i32>> = (0..planes.len())
        .map(|ci| {
            let (cw, ch, _, _) = g.c[ci];
            let (h, v) = s.hv[ci];
            let (p, pw) = (&planes[ci].0, planes[ci].1);
            let ha = axis(s.w, cw, h, g.hmax);
            let va = axis(s.h, ch, v, g.vmax);
            let mut out = vec![0i32; s.w * s.h];
            for y in 0..s.h {
                for x in 0..s.w {
                    out[y * s.w + x] = if h == g.hmax && v == g.vmax {
                        p[y * pw + x]
                    } else if nearest {
                        p[(y * v / g.vmax).min(ch - 1) * pw + (x * h / g.hmax).min(cw - 1)]
                    } else {
                        let (r0, r1, fy) = va[y];
                        let (c0, c1, fx) = ha[x];
                        let (dx, dy) = (2 * g.hmax as i32, 2 * g.vmax as i32);
                        let (fx, fy) = (fx as i32, fy as i32);
                        let top = p[r0 * pw + c0] * (dx - fx) + p[r0 * pw + c1] * fx;
                        let bot = p[r1 * pw + c0] * (dx - fx) + p[r1 * pw + c1] * fx;
                        (top * (dy - fy) + bot * fy + dx * dy / 2) / (dx * dy)
                    };
                }
            }
            out
        })
        .collect();
    let ycc = |y: i32, cb: i32, cr: i32| -> [i32; 3] {
        let (y, cb, cr) = (y as f64, (cb - center) as f64, (cr - center) as f64);
        [y + 1.402 * cr, y - 0.344136 * cb - 0.714136 * cr, y + 1.772 * cb].map(|v| (v.round() as i32).clamp(0, maxv))
    };
    let n = s.w * s.h;
    let ch = match s.color.comps() {
        1 => 1,
        3 => 3,
        _ => 4,
    };
    let mut out = Vec::with_capacity(n * ch);
    for i in 0..n {
        match s.color {
            Color::Grey => out.push(up[0][i]),
            Color::RgbIds | Color::RgbApp14 => out.extend([up[0][i], up[1][i], up[2][i]]),
            Color::Jfif | Color::Plain => out.extend(ycc(up[0][i], up[1][i], up[2][i])),
            Color::CmykPlain => out.extend([up[0][i], up[1][i], up[2][i], up[3][i]]),
            Color::CmykApp14 => out.extend([up[0][i], up[1][i], up[2][i], up[3][i]].map(|v| maxv - v)),
            Color::Ycck => {
                let c = ycc(up[0][i], up[1][i], up[2][i]);
                out.extend([c[0], c[1], c[2], up[3][i]].map(|v| maxv - v));
            }
        }
    }
    (out, ch)
}

/// The decoded samples at the file's precision.
fn samples(r: &Raster, precision: u8) -> Vec<i32> {
    let b = r.to_bytes();
    if r.format().depth == Depth::U8 {
        assert!(precision <= 8);
        b.iter().map(|&v| (v >> (8 - precision)) as i32).collect()
    } else {
        b.chunks(2).map(|c| (u16::from_ne_bytes([c[0], c[1]]) >> (16 - precision)) as i32).collect()
    }
}

fn opts_keep() -> DecodeOptions {
    DecodeOptions { cmyk: CmykOutput::Keep, ..DecodeOptions::default() }
}

fn check_against_reference(s: &Spec, nearest: bool) {
    let e = encode(s);
    let o = DecodeOptions { upsampling: if nearest { Upsampling::Nearest } else { Upsampling::Linear }, ..opts_keep() };
    let d = jpeg::decode(&e.file, &o).unwrap_or_else(|err| panic!("{s:?}: {err}"));
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let (want, ch) = reference(s, &e, nearest);
    assert_eq!(d.raster.format().mode.channels(), ch);
    let got = samples(&d.raster, s.precision);
    let tol = match s.color {
        Color::Jfif | Color::Plain | Color::Ycck => 3,
        _ => 1,
    };
    let mut worst = 0;
    for (a, b) in got.iter().zip(&want) {
        worst = worst.max((a - b).abs());
    }
    assert!(worst <= tol, "{s:?}: worst difference {worst}");
}

const COLORS: [Color; 8] = [
    Color::Grey,
    Color::Jfif,
    Color::Plain,
    Color::RgbIds,
    Color::RgbApp14,
    Color::CmykApp14,
    Color::CmykPlain,
    Color::Ycck,
];

#[test]
fn every_colour_and_common_sampling() {
    let samplings: [&[(usize, usize)]; 5] =
        [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)], &[(4, 1), (1, 1)]];
    for (i, color) in COLORS.into_iter().enumerate() {
        for (j, smp) in samplings.iter().enumerate() {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for precision in [8u8, 12] {
                let s = Spec {
                    hv: hv.clone(),
                    precision,
                    seed: (i * 10 + j) as u64,
                    kind: j as u32,
                    ..Spec::new(37, 21, color)
                };
                check_against_reference(&s, false);
                check_against_reference(&s, true);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]
    #[test]
    fn random_files_match_the_reference(w in 1..50usize, h in 1..50usize, ci in 0..8usize, hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                        twelve: bool, interleave: bool, restart in 0..6u16, quality in 1..400u32,
                                        seed: u64, kind in 0..3u32, nearest: bool, std: bool) {
        let color = COLORS[ci];
        let hv = hv[..color.comps()].to_vec();
        let precision = if twelve { 12 } else { 8 };
        let s = Spec { hv, precision, interleave, restart, quality, seed, kind, std_tables: std && !twelve, ..Spec::new(w, h, color) };
        check_against_reference(&s, nearest);
    }
}

// ---------------------------------------------------------------- pieces, damage

fn in_pieces(f: &[u8], sizes: &[usize], o: &DecodeOptions) -> Result<jpeg::Decoded, ImagingError> {
    let mut d = JpegDecoder::new(o);
    let mut i = 0;
    let mut k = 0;
    while i < f.len() {
        let n = sizes[k % sizes.len()].max(1).min(f.len() - i);
        d.feed(&f[i..i + n])?;
        i += n;
        k += 1;
    }
    d.finish()
}

fn same(a: &Result<jpeg::Decoded, ImagingError>, b: &Result<jpeg::Decoded, ImagingError>) {
    match (a, b) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.raster, b.raster);
            assert_eq!(a.meta, b.meta);
            assert_eq!(a.warnings, b.warnings);
            assert_eq!(a.header, b.header);
            assert_eq!(a.trailing_bytes, b.trailing_bytes);
        }
        (Err(a), Err(b)) => assert_eq!(a, b),
        (a, b) => panic!("whole and pieces disagree: {:?} vs {:?}", a.as_ref().err(), b.as_ref().err()),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn pieces_match_whole_files_even_damaged(w in 1..40usize, h in 1..40usize, ci in 0..8usize, restart in 0..4u16,
                                             seed: u64, damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
                                             cut in prop::option::of(any::<prop::sample::Index>()),
                                             sizes in prop::collection::vec(1..300usize, 1..5), partial: bool, strict: bool) {
        let s = Spec { restart, seed, hv: vec![(2, 1); 1].into_iter().chain(std::iter::repeat((1, 1))).take(COLORS[ci].comps()).collect(), ..Spec::new(w, h, COLORS[ci]) };
        let mut f = encode(&s).file;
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

fn find(f: &[u8], pat: &[u8]) -> usize {
    f.windows(pat.len()).position(|w| w == pat).expect("pattern")
}

fn restart_file() -> (Spec, Enc) {
    let s = Spec { restart: 2, seed: 9, kind: 1, ..Spec::new(64, 16, Color::Grey) };
    let e = encode(&s);
    (s, e)
}

/// Blocks (8 x 8 tiles of a grey image) that equal the reference.
fn good_blocks(s: &Spec, e: &Enc, r: &Raster) -> Vec<bool> {
    let (want, _) = reference(s, e, false);
    let got = samples(r, 8);
    let (bx, by) = (s.w.div_ceil(8), s.h.div_ceil(8));
    let mut ok = vec![true; bx * by];
    for y in 0..s.h {
        for x in 0..s.w {
            if (got[y * s.w + x] - want[y * s.w + x]).abs() > 1 {
                ok[(y / 8) * bx + x / 8] = false;
            }
        }
    }
    ok
}

#[test]
fn damaged_data_is_an_error_or_skipped() {
    let (s, e) = restart_file();
    let partial = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    // a bad code in the first interval
    let mut f = e.file.clone();
    let at = e.scans[0] + 1;
    f[at..at + 4].copy_from_slice(&[0xFF, 0, 0xFF, 0]);
    let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Format);
    assert_eq!(err.message, "bad Huffman code in the scan data");
    let d = jpeg::decode(&f, &partial).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].message.ends_with("; the damaged blocks were skipped"));
    let ok = good_blocks(&s, &e, &d.raster);
    assert_eq!(ok.len(), 16);
    assert!(ok[2..].iter().all(|&b| b), "{ok:?}");

    // RST1 and the data of intervals 2 and 3 lost: decoding goes on after RST3
    let mut f = e.file.clone();
    let r1 = find(&f, &[0xFF, 0xD1]);
    let r3 = find(&f, &[0xFF, 0xD3]);
    f.drain(r1..r3);
    let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.message, "restart marker RST3 where RST1 was expected");
    assert_eq!(err.offset, Some(r1 as u64));
    let d = jpeg::decode(&f, &partial).unwrap();
    let ok = good_blocks(&s, &e, &d.raster);
    assert_eq!(
        ok,
        [true, true, true, true, false, false, false, false, true, true, true, true, true, true, true, true]
    );
    assert_eq!(d.raster.to_bytes()[8 * 4 + 1], 128);

    // RST1 removed: the data of interval 2 reads as junk up to RST2
    let mut f = e.file.clone();
    f.drain(r1..r1 + 2);
    let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.message, "restart marker RST2 where RST1 was expected");
    let d = jpeg::decode(&f, &partial).unwrap();
    let ok = good_blocks(&s, &e, &d.raster);
    assert_eq!(ok, [true, true, true, true, false, false, true, true, true, true, true, true, true, true, true, true]);

    // the file cut inside the scan
    let f = &e.file[..e.scans[0] + 20];
    let err = jpeg::decode(f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(err.message, "the file ends inside the scan data");
    let d = jpeg::decode(f, &partial).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert_eq!((d.raster.width(), d.raster.height()), (64, 16));
    assert_eq!(*d.raster.to_bytes().last().unwrap(), 128);

    // with no restart markers the rest of the scan is lost
    let s2 = Spec { restart: 0, ..s.clone() };
    let e2 = encode(&s2);
    let mut f = e2.file.clone();
    let at = e2.scans[0] + 1;
    f[at..at + 4].copy_from_slice(&[0xFF, 0, 0xFF, 0]);
    let d = jpeg::decode(&f, &partial).unwrap();
    let ok = good_blocks(&s2, &e2, &d.raster);
    assert!(!ok[15]);
}

// ---------------------------------------------------------------- structure

fn grey_file() -> Vec<u8> {
    encode(&Spec { seed: 3, ..Spec::new(16, 16, Color::Grey) }).file
}

fn err_of(f: &[u8]) -> ImagingError {
    jpeg::decode(f, &DecodeOptions::default()).unwrap_err()
}

#[test]
fn structural_errors() {
    assert_eq!(err_of(b"GIF89a").to_string(), "not a JPEG file at byte 0");
    assert_eq!(err_of(&[0xFF]).to_string(), "not a JPEG file at byte 0");
    let f = grey_file();
    let sof = find(&f, &[0xFF, 0xC0]);
    let with = |i: usize, v: u8| {
        let mut g = f.clone();
        g[i] = v;
        g
    };
    for (code, msg) in [
        (0xCA, "arithmetic-coded JPEG is not supported yet"),
        (0xCB, "arithmetic-coded JPEG is not supported yet"),
        (0xC9, "arithmetic-coded JPEG is not supported yet"),
        (0xC5, "hierarchical JPEG is not supported"),
        (0xF7, "JPEG-LS files are not supported"),
    ] {
        let e = err_of(&with(sof + 1, code));
        assert_eq!(e.message, msg);
        assert_eq!(e.offset, Some(sof as u64));
    }
    assert_eq!(err_of(&with(sof + 4, 12)).message, "a baseline JPEG must have 8-bit precision");
    assert_eq!(err_of(&with(sof + 4, 10)).message, "10-bit precision is not supported (8 or 12 bits)");
    let mut g = f.clone();
    g[sof + 5..sof + 7].fill(0);
    assert_eq!(err_of(&g).message, "the frame's height is zero and no DNL marker follows the first scan");
    let mut g = f.clone();
    g[sof + 7..sof + 9].fill(0);
    assert_eq!(err_of(&g).message, "the image width is zero");
    assert_eq!(err_of(&with(sof + 11, 0x51)).message, "sampling factors must be 1 to 4");
    let dht = find(&f, &[0xFF, 0xC4]);
    let mut g = f.clone();
    g[dht + 5] = 3; // three one-bit codes
    assert!(err_of(&g).message.starts_with("bad Huffman table"));
    let sos = find(&f, &[0xFF, 0xDA]);
    assert_eq!(err_of(&with(sos + 6, 0x22)).message, "Huffman table DC 2 is not defined");
    assert_eq!(err_of(&with(sos + 5, 9)).message, "the scan names component 9, which the frame does not have");
    let mut g = f[..sof].to_vec();
    g.extend(&f[sos..]);
    assert_eq!(err_of(&g).message, "a scan comes before the frame header");
    let mut g = f[..sos].to_vec();
    g.extend(&f[sof..sos]);
    g.extend(&f[sos..]);
    assert_eq!(err_of(&g).message, "a second frame header");
    let e = jpeg::decode(
        &f,
        &DecodeOptions { limits: Limits { max_pixels: 100, ..Limits::default() }, ..DecodeOptions::default() },
    )
    .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    assert_eq!(err_of(&f[..sos]).message, "the file has no image data (no scan)");
    assert_eq!(err_of(&f[..sof]).message, "the file ends before the frame header");
    let mut two = Spec::new(8, 8, Color::Plain);
    two.hv = vec![(1, 1); 3];
    let g = encode(&two).file;
    let sof = find(&g, &[0xFF, 0xC0]);
    let mut h = g.clone();
    h[sof + 9] = 2;
    assert!(err_of(&h).message.starts_with("the frame header's length"));
}

#[test]
fn soft_problems_warn_or_fail_when_strict() {
    let f = grey_file();
    let good = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    let sos = find(&f, &[0xFF, 0xDA]);
    let mut cases: Vec<(Vec<u8>, &str)> = vec![
        ([&f[..sos], b"xyz".as_slice(), &f[sos..]].concat(), "3 junk bytes before marker 0xFFDA"),
        (f[..f.len() - 2].to_vec(), "the file ends without an EOI marker"),
        ([&f[..], b"more"].concat(), "data after the EOI marker"),
        ([&f[..sos], &[0xFF, 0xD3], &f[sos..]].concat(), "unexpected restart marker RST3"),
    ];
    let (m, b) = jfif(1, 72, 72);
    let mut short = vec![];
    seg(&mut short, m, &b[..9]);
    cases.push(([&f[..2], &short, &f[2..]].concat(), "bad JFIF segment"));
    let mut icc = vec![];
    seg(&mut icc, 0xE2, &[b"ICC_PROFILE\0".as_slice(), &[2, 2], b"half"].concat());
    cases.push((
        [&f[..2], &icc, &f[2..]].concat(),
        "the ICC profile's chunks are incomplete or inconsistent; the profile was dropped",
    ));
    for (g, msg) in cases {
        let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
        assert_eq!(d.warnings.len(), 1, "{msg}: {:?}", d.warnings);
        assert_eq!(d.warnings[0].message, msg);
        assert_eq!(d.raster, good.raster);
        assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, msg);
    }
    // no Huffman tables: the standard ones
    let s = Spec { std_tables: true, ..Spec::new(30, 20, Color::Jfif) };
    let with_dht = jpeg::decode(&encode(&s).file, &DecodeOptions::default()).unwrap();
    let without = jpeg::decode(&encode(&Spec { no_dht: true, ..s }).file, &DecodeOptions::default()).unwrap();
    assert_eq!(without.raster, with_dht.raster);
    assert_eq!(without.warnings[0].message, "the file has no Huffman tables; the standard ones are used");
}

// ---------------------------------------------------------------- metadata, colour, header

fn tiff(entries: &[(u16, u16, u32, u32)], extra: &[u8]) -> Vec<u8> {
    let mut t = b"MM\0\x2a\0\0\0\x08".to_vec();
    t.extend((entries.len() as u16).to_be_bytes());
    for &(tag, typ, count, v) in entries {
        t.extend(tag.to_be_bytes());
        t.extend(typ.to_be_bytes());
        t.extend(count.to_be_bytes());
        if typ == 3 {
            t.extend((v as u16).to_be_bytes());
            t.extend([0, 0]);
        } else {
            t.extend(v.to_be_bytes());
        }
    }
    t.extend([0, 0, 0, 0]);
    t.extend(extra);
    t
}

#[test]
fn metadata_is_read() {
    let icc: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
    let chunk = |i: u8, part: &[u8]| (0xE2, [b"ICC_PROFILE\0".as_slice(), &[i, 3], part].concat());
    // EXIF: orientation 6 and 300 dpi
    let n = 3u32;
    let off = 8 + 2 + 12 * n + 4;
    let exif = tiff(
        &[(0x0112, 3, 1, 6), (0x011A, 5, 1, off), (0x011B, 5, 1, off + 8)],
        &[0, 0, 1, 44, 0, 0, 0, 1, 0, 0, 1, 44, 0, 0, 0, 1],
    );
    let mut s = Spec::new(24, 16, Color::Grey);
    s.pre = vec![
        jfif(2, 40, 50),
        (0xE1, [b"Exif\0\0".as_slice(), &exif].concat()),
        chunk(2, &icc[100..200]),
        chunk(1, &icc[..100]),
        chunk(3, &icc[200..]),
        (0xE1, [b"http://ns.adobe.com/xap/1.0/\0".as_slice(), "<x:xmpmeta>é</x:xmpmeta>".as_bytes()].concat()),
        (0xFE, b"caf\xe9".to_vec()),
        (0xFE, "café".as_bytes().to_vec()),
        (0xE3, b"Meta\0data".to_vec()),
    ];
    let e = encode(&s);
    let d = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let m = &d.meta;
    assert_eq!(m.density, Some(Density { x: 4000, y: 5000, unit: DensityUnit::Meter }));
    assert_eq!(m.icc.as_ref().unwrap().data, icc);
    assert_eq!(m.text_value("XML:com.adobe.xmp"), Some("<x:xmpmeta>é</x:xmpmeta>"));
    let comments: Vec<&str> = m.text.iter().filter(|t| t.key == "Comment").map(|t| t.value.as_str()).collect();
    assert_eq!(comments, ["café", "café"]);
    assert_eq!(m.jpeg_segments.len(), 1);
    assert_eq!(m.jpeg_segments[0].app_number(), Some(3));
    assert_eq!(m.orientation, Orientation::Normal);
    assert_eq!((d.raster.width(), d.raster.height()), (16, 24));
    let plain = jpeg::decode(&e.file, &DecodeOptions { apply_orientation: false, ..DecodeOptions::default() }).unwrap();
    assert_eq!(plain.meta.orientation, Orientation::Rotate90);
    assert_eq!(plain.raster.orient(Orientation::Rotate90).unwrap(), d.raster);
    assert_eq!(plain.meta.exif.as_ref().unwrap(), &exif);
    // the orientation tag reads 1 once applied
    let mut fixed = exif.clone();
    fixed[8 + 2 + 8 + 1] = 1;
    assert_eq!(m.exif.as_ref().unwrap(), &fixed);

    let bare = jpeg::decode(&e.file, &DecodeOptions { keep_metadata: false, ..DecodeOptions::default() }).unwrap();
    assert!(bare.meta.text.is_empty() && bare.meta.icc.is_none() && bare.meta.exif.is_none());
    assert!(bare.meta.jpeg_segments.is_empty());
    assert_eq!(bare.meta.density, m.density);
    assert_eq!(bare.raster, d.raster);

    // density from EXIF when there is no JFIF segment
    s.pre.remove(0);
    let d = jpeg::decode(&encode(&s).file, &DecodeOptions::default()).unwrap();
    assert_eq!(d.meta.density, Some(Density { x: 300, y: 300, unit: DensityUnit::Inch }));

    let small = DecodeOptions { limits: Limits { max_metadata: 200, ..Limits::default() }, ..DecodeOptions::default() };
    let e2 = jpeg::decode(&encode(&s).file, &small).unwrap_err();
    assert_eq!((e2.kind, e2.message.as_str()), (ErrorKind::Limit, "metadata is larger than the limits allow"));
}

#[test]
fn colour_rules_and_header() {
    let cases = [
        (Color::Grey, JpegColor::Grey, Mode::Grey),
        (Color::Jfif, JpegColor::YCbCr, Mode::Rgb),
        (Color::Plain, JpegColor::YCbCr, Mode::Rgb),
        (Color::RgbIds, JpegColor::Rgb, Mode::Rgb),
        (Color::RgbApp14, JpegColor::Rgb, Mode::Rgb),
        (Color::CmykApp14, JpegColor::Cmyk, Mode::Rgb),
        (Color::CmykPlain, JpegColor::Cmyk, Mode::Rgb),
        (Color::Ycck, JpegColor::Ycck, Mode::Rgb),
    ];
    for (c, jc, mode) in cases {
        let s = Spec { restart: 3, ..Spec::new(20, 12, c) };
        let f = encode(&s).file;
        let h = jpeg::probe(&f).unwrap();
        assert_eq!(h.color, jc);
        assert_eq!((h.width, h.height, h.precision, h.process, h.restart_interval), (20, 12, 8, Process::Baseline, 3));
        assert_eq!(h.jfif, c == Color::Jfif);
        let d = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
        assert_eq!(d.raster.format(), PixelFormat::new(mode, Depth::U8));
        assert_eq!(d.header, h);
        if c.comps() == 4 {
            let ink = jpeg::decode(&f, &opts_keep()).unwrap().raster;
            assert_eq!(ink.format().mode, Mode::Cmyk);
            let (a, b) = (ink.to_bytes(), d.raster.to_bytes());
            for i in 0..20 * 12 {
                let k = a[i * 4 + 3] as u32;
                for ch in 0..3 {
                    let want = ((255 - a[i * 4 + ch] as u32) * (255 - k) + 127) / 255;
                    assert_eq!(b[i * 3 + ch] as u32, want);
                }
            }
        }
    }
    // an APP14 segment after the frame header still counts
    let f = encode(&Spec::new(8, 8, Color::Plain)).file;
    let sos = find(&f, &[0xFF, 0xDA]);
    let mut seg14 = vec![];
    let (m, b) = app14(0);
    seg(&mut seg14, m, &b);
    let g = [&f[..sos], &seg14, &f[sos..]].concat();
    assert_eq!(jpeg::probe(&g).unwrap().color, JpegColor::Rgb);
    assert_eq!(jpeg::decode(&g, &DecodeOptions::default()).unwrap().header.color_transform, Some(0));
}

#[test]
fn twelve_bit_output_and_readers() {
    let s = Spec { precision: 12, ..Spec::new(19, 9, Color::Jfif) };
    let f = encode(&s).file;
    let d = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::new(Mode::Rgb, Depth::U16));
    assert_eq!(d.header.process, Process::Extended);
    assert_eq!(d.meta.significant_bits, Some([12, 12, 12, 0]));
    for c in d.raster.to_bytes().chunks(2) {
        let v = u16::from_ne_bytes([c[0], c[1]]);
        assert_eq!(v, (v >> 4) << 4 | v >> 12);
    }
    let r = jpeg::decode_reader(std::io::Cursor::new(&f), &DecodeOptions::default()).unwrap();
    assert_eq!(r.raster, d.raster);
}

#[test]
fn cmyk_rasters_convert_through_rgb() {
    let mut r = Raster::new(3, 1, PixelFormat::new(Mode::Cmyk, Depth::U8)).unwrap();
    assert!(r.format().mode.has_color() && !r.format().mode.has_alpha());
    r.fill([1.0, 0.0, 0.0, 1.0]);
    assert_eq!(r.to_bytes()[..4], [0, 255, 255, 0]);
    let rgb = r.convert(PixelFormat::RGB8, &Default::default()).unwrap();
    assert_eq!(rgb.to_bytes()[..3], [255, 0, 0]);
    let back = rgb.convert(r.format(), &Default::default()).unwrap();
    assert_eq!(back, r);
    let ink = Raster::from_bytes(1, 1, PixelFormat::new(Mode::Cmyk, Depth::U8), &[0, 0, 0, 255]).unwrap();
    assert_eq!(ink.get_pixel(0, 0), Some([0.0, 0.0, 0.0, 1.0]));
    let png = brightkiln::imaging::png::encode(&ink, &Default::default()).unwrap();
    let p = brightkiln::imaging::png::decode(&png, &Default::default()).unwrap();
    assert_eq!(p.raster.get_pixel(0, 0), Some([0.0, 0.0, 0.0, 1.0]));
    assert_eq!(brightkiln::imaging::pnm::encode(&ink).unwrap()[..2], *b"P6");
}

#[test]
fn agrees_with_the_dev_reference_decoder() {
    use image::codecs::jpeg::JpegEncoder;
    use image::ExtendedColorType;
    let mut files = Vec::new();
    for (i, smp) in [[(1, 1), (1, 1), (1, 1)], [(2, 1), (1, 1), (1, 1)], [(2, 2), (1, 1), (1, 1)]].iter().enumerate() {
        let s = Spec { hv: smp.to_vec(), seed: i as u64, kind: 2, ..Spec::new(45, 33, Color::Jfif) };
        files.push((encode(&s).file, 3));
    }
    files.push((encode(&Spec { seed: 4, ..Spec::new(45, 33, Color::Grey) }).file, 1));
    let mut r = Lcg(8);
    for (ct, n) in [(ExtendedColorType::Rgb8, 3), (ExtendedColorType::L8, 1)] {
        let px: Vec<u8> = (0..61 * 47 * n).map(|i| ((i / n % 61) as u32 * 4 + r.below(16)) as u8).collect();
        for q in [50u8, 90] {
            let mut out = Vec::new();
            JpegEncoder::new_with_quality(&mut out, q).encode(&px, 61, 47, ct).unwrap();
            files.push((out, n));
        }
    }
    for (k, (f, n)) in files.iter().enumerate() {
        let ours = jpeg::decode(f, &DecodeOptions::default()).unwrap().raster.to_bytes();
        let theirs = image::load_from_memory_with_format(f, image::ImageFormat::Jpeg).unwrap();
        let theirs = if *n == 3 { theirs.to_rgb8().into_raw() } else { theirs.to_luma8().into_raw() };
        assert_eq!(ours.len(), theirs.len());
        let worst = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        let mean = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).sum::<i32>() as f64
            / ours.len() as f64;
        assert!(worst <= 3 && mean <= 0.3, "file {k}: worst {worst}, mean {mean}");
    }
}

#[test]
fn offsets_count_bytes_after_the_end() {
    let f = grey_file();
    let sos = find(&f, &[0xFF, 0xDA]);
    let g = [&f[..sos], &[0xFF, 0xD9], b"trailing data"].concat();
    let whole = jpeg::decode(&g, &DecodeOptions::default());
    assert_eq!(whole.as_ref().unwrap_err().offset, Some(g.len() as u64));
    same(&whole, &in_pieces(&g, &[3], &DecodeOptions::default()));
}

// ---------------------------------------------------------------- progressive

/// One progressive scan: components (frame indices), band, successive approximation.
#[derive(Clone, Debug)]
struct PScan {
    comps: Vec<usize>,
    ss: u8,
    se: u8,
    ah: u8,
    al: u8,
}

fn ps(comps: &[usize], ss: u8, se: u8, ah: u8, al: u8) -> PScan {
    PScan { comps: comps.to_vec(), ss, se, ah, al }
}

/// An item of a progressive scan: a Huffman symbol (table slot ac * 2 + t) or raw bits.
#[derive(Clone, Copy, Debug)]
enum It {
    S(usize, u8),
    B(u32, u32),
}

/// A progressive file and where each scan's data starts.
struct Prog {
    file: Vec<u8>,
    scans: Vec<usize>,
}

/// The sequential file's segments up to its first table or scan, with its SOF turned into SOF2.
fn prog_prefix(f: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut i = 2;
    let mut ids = Vec::new();
    let mut out = f[..2].to_vec();
    loop {
        assert_eq!(f[i], 0xFF);
        let m = f[i + 1];
        if m == 0xC4 || m == 0xDA {
            return (out, ids);
        }
        let len = (f[i + 2] as usize) << 8 | f[i + 3] as usize;
        let mut seg = f[i..i + 2 + len].to_vec();
        if m == 0xC0 || m == 0xC1 {
            seg[1] = 0xC2;
            let n = seg[9] as usize;
            ids = (0..n).map(|c| seg[10 + 3 * c]).collect();
        }
        out.extend(seg);
        i += 2 + len;
    }
}

fn flush_eob(v: &mut Vec<It>, slot: usize, eobrun: &mut u32, pending: &mut Vec<u32>) {
    if *eobrun > 0 {
        let r = 31 - eobrun.leading_zeros();
        v.push(It::S(slot, (r << 4) as u8));
        v.push(It::B(*eobrun - (1 << r), r));
        v.extend(pending.iter().map(|&b| It::B(b, 1)));
        pending.clear();
        *eobrun = 0;
    }
}

/// Items of one AC first block (band ss..=se, point transform al).
fn ac_first_block(b: &[i32], sc: &PScan, slot: usize, eobrun: &mut u32, v: &mut Vec<It>) {
    let mut run = 0u32;
    let mut none = Vec::new();
    for k in sc.ss as usize..=sc.se as usize {
        let x = b[ZZ[k]];
        let t = (x.unsigned_abs() >> sc.al) as i32;
        if t == 0 {
            run += 1;
            continue;
        }
        flush_eob(v, slot, eobrun, &mut none);
        while run > 15 {
            v.push(It::S(slot, 0xF0));
            run -= 16;
        }
        let t = if x < 0 { -t } else { t };
        let s = size_of(t);
        v.push(It::S(slot, (run << 4 | s) as u8));
        v.push(It::B(bits_of(t, s), s));
        run = 0;
    }
    if run > 0 {
        *eobrun += 1;
        if *eobrun == 0x7FFF {
            flush_eob(v, slot, eobrun, &mut none);
        }
    }
}

/// Items of one AC refinement block (band ss..=se, bit al), with correction bits buffered as the standard lays out.
fn ac_refine_block(b: &[i32], sc: &PScan, slot: usize, eobrun: &mut u32, pending: &mut Vec<u32>, v: &mut Vec<It>) {
    let (ss, se) = (sc.ss as usize, sc.se as usize);
    let abs: Vec<u32> =
        (0..64).map(|k| if k >= ss && k <= se { b[ZZ[k]].unsigned_abs() >> sc.al } else { 0 }).collect();
    let eob = (ss..=se).rev().find(|&k| abs[k] == 1).unwrap_or(0);
    let mut run = 0u32;
    let mut cur: Vec<u32> = Vec::new();
    for k in ss..=se {
        let t = abs[k];
        if t == 0 {
            run += 1;
            continue;
        }
        while run > 15 && k <= eob {
            flush_eob(v, slot, eobrun, pending);
            v.push(It::S(slot, 0xF0));
            run -= 16;
            v.extend(cur.iter().map(|&x| It::B(x, 1)));
            cur.clear();
        }
        if t > 1 {
            cur.push(t & 1);
            continue;
        }
        flush_eob(v, slot, eobrun, pending);
        v.push(It::S(slot, (run << 4 | 1) as u8));
        v.push(It::B((b[ZZ[k]] > 0) as u32, 1));
        v.extend(cur.iter().map(|&x| It::B(x, 1)));
        cur.clear();
        run = 0;
    }
    if run > 0 || !cur.is_empty() {
        *eobrun += 1;
        pending.extend(cur);
        if *eobrun == 0x7FFF || pending.len() > 937 {
            flush_eob(v, slot, eobrun, pending);
        }
    }
}

/// Writes the coefficients of a sequential file as a progressive one with this script; `extra_eob` lengthens the
/// last end-of-band run of every AC scan past its end.
fn prog_file(s: &Spec, e: &Enc, script: &[PScan], extra_eob: u32) -> Prog {
    let g = geo(s);
    let (mut f, ids) = prog_prefix(&e.file);
    let nt = if s.color.comps() == 1 { 1 } else { 2 };
    let tq = |ci: usize| if ci == 0 { 0 } else { nt - 1 };
    let mut scans = Vec::new();
    for sc in script {
        let mut mcus: Vec<Vec<(usize, usize)>> = Vec::new();
        if sc.comps.len() == 1 {
            let ci = sc.comps[0];
            let (cw, ch, bw, _) = g.c[ci];
            for by in 0..ch.div_ceil(8) {
                for bx in 0..cw.div_ceil(8) {
                    mcus.push(vec![(ci, by * bw + bx)]);
                }
            }
        } else {
            for my in 0..g.mcuy {
                for mx in 0..g.mcux {
                    let mut m = Vec::new();
                    for &ci in &sc.comps {
                        let (h, v) = s.hv[ci];
                        for y in 0..v {
                            for x in 0..h {
                                m.push((ci, (my * v + y) * g.c[ci].2 + mx * h + x));
                            }
                        }
                    }
                    mcus.push(m);
                }
            }
        }
        let ri = s.restart as usize;
        let mut items: Vec<Vec<It>> = Vec::new();
        let mut preds = [0i32; 4];
        let (mut eobrun, mut pending) = (0u32, Vec::new());
        let slot = |ci: usize| if sc.ss == 0 { tq(ci) } else { 2 + tq(ci) };
        for (i, m) in mcus.iter().enumerate() {
            if ri > 0 && i > 0 && i.is_multiple_of(ri) {
                let last = items.last_mut().unwrap();
                flush_eob(last, slot(sc.comps[0]), &mut eobrun, &mut pending);
                preds = [0; 4];
            }
            let mut v = Vec::new();
            for &(ci, bi) in m {
                let b = &e.coef[ci][bi * 64..bi * 64 + 64];
                match (sc.ss, sc.ah) {
                    (0, 0) => {
                        let x = b[0] >> sc.al;
                        let diff = x - preds[ci];
                        preds[ci] = x;
                        let n = size_of(diff);
                        v.push(It::S(slot(ci), n as u8));
                        v.push(It::B(bits_of(diff, n), n));
                    }
                    (0, _) => v.push(It::B((b[0] >> sc.al) as u32 & 1, 1)),
                    (_, 0) => ac_first_block(b, sc, slot(ci), &mut eobrun, &mut v),
                    _ => ac_refine_block(b, sc, slot(ci), &mut eobrun, &mut pending, &mut v),
                }
            }
            items.push(v);
        }
        if let Some(last) = items.last_mut() {
            if sc.ss > 0 && (eobrun > 0 || extra_eob > 0) {
                eobrun += extra_eob;
            }
            flush_eob(last, slot(sc.comps[0]), &mut eobrun, &mut pending);
        }
        let mut freq = vec![[0u64; 256]; 4];
        for it in items.iter().flatten() {
            if let It::S(t, sym) = *it {
                freq[t][sym as usize] += 1;
            }
        }
        let mut tabs = vec![vec![(0u32, 0u32); 256]; 4];
        let mut dht = Vec::new();
        for t in 0..4 {
            if freq[t].iter().all(|&c| c == 0) {
                continue;
            }
            let (counts, vals) = build_table(&freq[t]);
            tabs[t] = codes(&counts, &vals);
            dht.push(((t / 2) as u8) << 4 | (t % 2) as u8);
            dht.extend(counts);
            dht.extend(vals);
        }
        if !dht.is_empty() {
            seg(&mut f, 0xC4, &dht);
        }
        let mut sos = vec![sc.comps.len() as u8];
        for &ci in &sc.comps {
            sos.extend([ids[ci], (tq(ci) << 4 | tq(ci)) as u8]);
        }
        sos.extend([sc.ss, sc.se, sc.ah << 4 | sc.al]);
        seg(&mut f, 0xDA, &sos);
        scans.push(f.len());
        let mut w = BitW { out: Vec::new(), acc: 0, n: 0 };
        for (i, m) in items.iter().enumerate() {
            if ri > 0 && i > 0 && i.is_multiple_of(ri) {
                w.flush();
                w.out.extend([0xFF, 0xD0 + ((i / ri - 1) % 8) as u8]);
            }
            for &it in m {
                match it {
                    It::S(t, sym) => {
                        let (c, cl) = tabs[t][sym as usize];
                        assert!(cl > 0, "symbol {sym:#x} has no code");
                        w.put(c, cl);
                    }
                    It::B(b, l) => w.put(b, l),
                }
            }
        }
        w.flush();
        f.extend(w.out);
    }
    f.extend([0xFF, 0xD9]);
    Prog { file: f, scans }
}

/// Whether the components fit one interleaved MCU.
fn can_interleave(s: &Spec) -> bool {
    s.interleave && s.hv.len() > 1 && s.hv.iter().map(|&(h, v)| h * v).sum::<usize>() <= 10
}

/// DC scans over every component: one interleaved scan, or one per component.
fn dc_scans(s: &Spec, ah: u8, al: u8) -> Vec<PScan> {
    let n = s.hv.len();
    if can_interleave(s) {
        vec![ps(&(0..n).collect::<Vec<_>>(), 0, 0, ah, al)]
    } else {
        (0..n).map(|c| ps(&[c], 0, 0, ah, al)).collect()
    }
}

/// The usual ten-scan progression (six for one component).
fn std_script(s: &Spec) -> Vec<PScan> {
    let n = s.hv.len();
    let mut v = dc_scans(s, 0, 1);
    v.push(ps(&[0], 1, 5, 0, 2));
    for c in (1..n).rev() {
        v.push(ps(&[c], 1, 63, 0, 1));
    }
    v.push(ps(&[0], 6, 63, 0, 2));
    v.push(ps(&[0], 1, 63, 2, 1));
    v.extend(dc_scans(s, 1, 0));
    for c in (1..n).rev() {
        v.push(ps(&[c], 1, 63, 1, 0));
    }
    v.push(ps(&[0], 1, 63, 1, 0));
    v
}

/// A random valid script: random bands and approximation chains per component, merged in a random order.
fn random_script(s: &Spec, seed: u64) -> Vec<PScan> {
    let mut r = Lcg(seed);
    let n = s.hv.len();
    let chain = |r: &mut Lcg, comps: &[usize], ss: u8, se: u8| -> Vec<PScan> {
        let al0 = r.below(4) as u8;
        let mut v = vec![ps(comps, ss, se, 0, al0)];
        for a in (0..al0).rev() {
            v.push(ps(comps, ss, se, a + 1, a));
        }
        v
    };
    let shared_dc = can_interleave(s) && r.below(2) == 0;
    let mut global = if shared_dc { chain(&mut r, &(0..n).collect::<Vec<_>>(), 0, 0) } else { Vec::new() };
    let mut queues: Vec<Vec<PScan>> = Vec::new();
    for c in 0..n {
        let mut q = if shared_dc { Vec::new() } else { chain(&mut r, &[c], 0, 0) };
        let nb = 1 + r.below(4);
        let mut cuts: Vec<u8> = (0..nb - 1).map(|_| 2 + r.below(62) as u8).collect();
        cuts.push(1);
        cuts.push(64);
        cuts.sort_unstable();
        cuts.dedup();
        // bands, each with its own chain; chains of different bands interleave at random
        let mut bands: Vec<Vec<PScan>> = cuts.windows(2).map(|w| chain(&mut r, &[c], w[0], w[1] - 1)).collect();
        while bands.iter().any(|b| !b.is_empty()) {
            let live: Vec<usize> = (0..bands.len()).filter(|&i| !bands[i].is_empty()).collect();
            let i = live[r.below(live.len() as u32) as usize];
            q.push(bands[i].remove(0));
        }
        queues.push(q);
    }
    let mut out = Vec::new();
    if shared_dc {
        out.push(global.remove(0));
    }
    loop {
        let mut live: Vec<usize> = (0..n).filter(|&c| !queues[c].is_empty()).collect();
        if !global.is_empty() {
            live.push(n);
        }
        if live.is_empty() {
            return out;
        }
        let i = live[r.below(live.len() as u32) as usize];
        if i == n {
            out.push(global.remove(0));
        } else {
            out.push(queues[i].remove(0));
        }
    }
}

fn check_prog_twin(s: &Spec, script: &[PScan]) {
    let e = encode(s);
    let p = prog_file(s, &e, script, 0);
    let twin = jpeg::decode(&e.file, &opts_keep()).unwrap();
    let d = jpeg::decode(&p.file, &opts_keep()).unwrap_or_else(|err| panic!("{s:?} {script:?}: {err}"));
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!(d.header.process, Process::Progressive);
    assert!(d.raster == twin.raster, "{s:?} {script:?}: progressive and sequential differ");
}

#[test]
fn progressive_files_equal_their_sequential_twins() {
    let samplings: [&[(usize, usize)]; 4] = [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)]];
    for (i, color) in COLORS.into_iter().enumerate() {
        for (j, smp) in samplings.iter().enumerate() {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for precision in [8u8, 12] {
                for restart in [0u16, 3] {
                    for interleave in [true, false] {
                        let s = Spec {
                            hv: hv.clone(),
                            precision,
                            restart,
                            interleave,
                            seed: (i * 10 + j) as u64,
                            kind: j as u32,
                            ..Spec::new(37, 21, color)
                        };
                        check_prog_twin(&s, &std_script(&s));
                    }
                }
            }
        }
    }
    // the decoder counts the scans
    let s = Spec::new(16, 16, Color::Jfif);
    let p = prog_file(&s, &encode(&s), &std_script(&s), 0);
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    d.feed(&p.file).unwrap();
    assert_eq!(d.scans_done(), 10);
}

fn prog_case(w: usize, h: usize, ci: usize, hv: Vec<(usize, usize)>, twelve: bool, restart: u16, seed: u64) -> Spec {
    let color = COLORS[ci];
    let hv = hv[..color.comps()].to_vec();
    let precision = if twelve { 12 } else { 8 };
    Spec {
        hv,
        precision,
        restart,
        interleave: !seed.is_multiple_of(3),
        quality: 1 + (seed % 200) as u32,
        seed,
        kind: (seed % 3) as u32,
        ..Spec::new(w, h, color)
    }
}

/// Decodes in pieces, taking a snapshot after every piece; the last one (all fed) must equal the result.
fn pieces_with_snapshots(f: &[u8], sizes: &[usize], o: &DecodeOptions) -> Result<jpeg::Decoded, ImagingError> {
    let mut d = JpegDecoder::new(o);
    let (mut i, mut k) = (0, 0);
    let mut last = None;
    while i < f.len() {
        let n = sizes[k % sizes.len()].max(1).min(f.len() - i);
        let r = d.feed(&f[i..i + n]);
        last = d.snapshot().unwrap();
        r?;
        i += n;
        k += 1;
    }
    let done = d.finish()?;
    assert!(last.as_ref() == Some(&done.raster), "the last snapshot differs from the result");
    Ok(done)
}

fn random_prog(s: Spec, script_seed: u64, sizes: Vec<usize>) {
    let script = random_script(&s, script_seed);
    check_prog_twin(&s, &script);
    let p = prog_file(&s, &encode(&s), &script, 0);
    let o = DecodeOptions::default();
    let whole = jpeg::decode(&p.file, &o);
    same(&whole, &pieces_with_snapshots(&p.file, &sizes, &o));
}

fn damaged_prog(
    s: Spec,
    damage: Vec<(prop::sample::Index, u8)>,
    cut: Option<prop::sample::Index>,
    sizes: Vec<usize>,
    partial: bool,
    strict: bool,
) {
    let mut f = prog_file(&s, &encode(&s), &random_script(&s, s.seed), 0).file;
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

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_progressive_scripts_match_the_twin(w in 1..50usize, h in 1..50usize, ci in 0..8usize,
                                                 hv in prop::collection::vec((1..5usize, 1..5usize), 4), twelve: bool,
                                                 restart in 0..6u16, seed: u64, script: u64,
                                                 sizes in prop::collection::vec(1..400usize, 1..4)) {
        random_prog(prog_case(w, h, ci, hv, twelve, restart, seed), script, sizes);
    }

    #[test]
    fn damaged_progressive_files_give_the_same_whole_or_in_pieces(w in 1..40usize, h in 1..40usize, ci in 0..8usize,
                                                                  restart in 0..4u16, seed: u64,
                                                                  damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
                                                                  cut in prop::option::of(any::<prop::sample::Index>()),
                                                                  sizes in prop::collection::vec(1..300usize, 1..5), partial: bool, strict: bool) {
        let s = prog_case(w, h, ci, vec![(2, 1), (1, 1), (1, 1), (2, 1)], false, restart, seed);
        damaged_prog(s, damage, cut, sizes, partial, strict);
    }
}

#[test]
fn snapshots_show_the_image_as_it_arrives() {
    // grey, DC only at full precision first: after that scan every 8 x 8 block is flat
    let s = Spec { kind: 1, ..Spec::new(40, 24, Color::Grey) };
    let e = encode(&s);
    let script = [ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0)];
    let p = prog_file(&s, &e, &script, 0);
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    let second = find(&p.file[p.scans[0]..], &[0xFF, 0xC4]) + p.scans[0];
    assert!(second < p.scans[1]);
    d.feed(&p.file[..second + 2]).unwrap();
    assert_eq!(d.scans_done(), 1);
    let snap = d.snapshot().unwrap().unwrap();
    let px = snap.to_bytes();
    for y in 0..24 {
        for x in 0..40 {
            assert_eq!(px[y * 40 + x], px[(y / 8 * 8) * 40 + x / 8 * 8], "({x}, {y})");
        }
    }
    // the mean of each block is about that of the final image's block
    d.feed(&p.file[second + 2..]).unwrap();
    let fin = d.finish().unwrap().raster.to_bytes();
    for by in 0..3 {
        for bx in 0..5 {
            let sum: i32 = (0..64).map(|i| fin[(by * 8 + i / 8) * 40 + bx * 8 + i % 8] as i32).sum();
            assert!((sum / 64 - px[by * 8 * 40 + bx * 8] as i32).abs() <= 4);
        }
    }
    // blocks not reached yet are mid grey; a sequential file shows its rows as they arrive
    let s = Spec { restart: 5, seed: 3, ..Spec::new(40, 40, Color::Grey) };
    let e = encode(&s);
    let rst2 = find(&e.file, &[0xFF, 0xD1]);
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    d.feed(&e.file[..rst2 + 2]).unwrap();
    let px = d.snapshot().unwrap().unwrap().to_bytes();
    let whole = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap().raster.to_bytes();
    assert_eq!(px[..40 * 16], whole[..40 * 16]);
    assert!(px[40 * 16..].iter().all(|&v| v == 128));
    // after an error the snapshot still shows what was read
    let mut g = e.file.clone();
    let at = find(&g, &[0xFF, 0xD3]);
    g[at + 1] = 0xD5;
    let mut d = JpegDecoder::new(&DecodeOptions::default());
    assert!(d.feed(&g).is_err());
    let px = d.snapshot().unwrap().unwrap().to_bytes();
    assert_eq!(px[..40 * 16], whole[..40 * 16]);
}

#[test]
fn progressive_scan_problems() {
    let s = Spec { restart: 0, seed: 5, ..Spec::new(24, 16, Color::Jfif) };
    let e = encode(&s);
    let p = prog_file(&s, &e, &std_script(&s), 0);
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    // hard errors in a scan header (Ss, Se, Ah/Al are the 3 bytes before the data)
    let patch = |scan: usize, ss: u8, se: u8, a: u8| {
        let mut f = p.file.clone();
        let at = p.scans[scan];
        f[at - 3..at].copy_from_slice(&[ss, se, a]);
        (f, at)
    };
    for (scan, ss, se, a, msg) in [
        (0, 0, 5, 0x01, "spectral selection 0 to 5 is not valid"),
        (1, 1, 64, 0x02, "spectral selection 1 to 64 is not valid"),
        (1, 6, 5, 0x02, "spectral selection 6 to 5 is not valid"),
        (1, 1, 5, 0x0E, "successive approximation 0, 14 is not valid"),
        (5, 1, 63, 0x30, "successive approximation 3, 0 is not valid"),
    ] {
        let (f, at) = patch(scan, ss, se, a);
        let err = jpeg::decode(&f, &DecodeOptions::default()).unwrap_err();
        assert_eq!(err.message, msg);
        let sos = f[..at].windows(2).rposition(|w| w == [0xFF, 0xDA]).unwrap();
        assert_eq!(err.offset, Some(sos as u64));
    }
    let bad = prog_file(&s, &e, &[ps(&[0, 1, 2], 0, 0, 0, 0), ps(&[0, 1], 1, 63, 0, 0)], 0);
    assert_eq!(err_msg(&bad.file), "an AC scan must have exactly one component");
    // soft: an AC scan before its DC scan, a band coded twice, a refinement that does not follow
    for (script, msg) in [
        (vec![ps(&[0], 1, 63, 0, 0), ps(&[0], 0, 0, 0, 0)], "an AC scan of component 1 comes before its DC scan"),
        (
            vec![ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0), ps(&[0], 1, 63, 0, 0)],
            "coefficients 1 to 63 of component 1 are coded twice",
        ),
        (
            vec![ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 2), ps(&[0], 1, 63, 1, 0)],
            "a refinement scan of component 1 does not follow the earlier scans",
        ),
    ] {
        let g = Spec::new(16, 16, Color::Grey);
        let f = prog_file(&g, &encode(&g), &script, 0).file;
        let err = jpeg::decode(&f, &strict).unwrap_err();
        assert_eq!(err.message, msg);
        let d = jpeg::decode(&f, &DecodeOptions { allow_partial: true, ..DecodeOptions::default() }).unwrap();
        assert_eq!(d.warnings[0].message, msg);
    }
    // an end-of-band run past the end of the scan: a warning, the image is fine
    let g = Spec { seed: 2, ..Spec::new(32, 32, Color::Grey) };
    let ge = encode(&g);
    let f = prog_file(&g, &ge, &[ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0)], 5).file;
    let d = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.warnings[0].message, "an end-of-band run goes past the end of its scan");
    assert_eq!(d.raster, jpeg::decode(&ge.file, &DecodeOptions::default()).unwrap().raster);
    assert!(jpeg::decode(&f, &strict).is_err());
    // too many scans
    let o = DecodeOptions { max_scans: 9, ..DecodeOptions::default() };
    let err = jpeg::decode(&p.file, &o).unwrap_err();
    assert_eq!((err.kind, err.message.as_str()), (ErrorKind::Limit, "the file has more than 9 scans"));
    assert!(jpeg::decode(&p.file, &DecodeOptions { max_scans: 10, ..o }).is_ok());
}

fn err_msg(f: &[u8]) -> String {
    jpeg::decode(f, &DecodeOptions::default()).unwrap_err().message
}

#[test]
fn damaged_progressive_scans_keep_the_earlier_scans() {
    let s = Spec { restart: 2, seed: 11, kind: 1, ..Spec::new(64, 16, Color::Grey) };
    let e = encode(&s);
    let script = [ps(&[0], 0, 0, 0, 0), ps(&[0], 1, 63, 0, 0)];
    let p = prog_file(&s, &e, &script, 0);
    // the AC scan's first restart interval goes missing
    let r0 = find(&p.file[p.scans[1]..], &[0xFF, 0xD0]) + p.scans[1];
    let f = [&p.file[..p.scans[1]], &p.file[r0..]].concat();
    assert!(jpeg::decode(&f, &DecodeOptions::default()).is_err());
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    let d = jpeg::decode(&f, &o).unwrap();
    assert!(d.warnings[0].message.ends_with("; the damaged blocks were skipped"), "{:?}", d.warnings);
    // the blocks after the damaged interval are exact; the damaged ones still have their DC (no mid grey)
    let twin = jpeg::decode(&e.file, &DecodeOptions::default()).unwrap().raster.to_bytes();
    let got = d.raster.to_bytes();
    for y in 0..16 {
        for x in 0..64 {
            let block = (y / 8) * 8 + x / 8;
            if block >= 2 {
                assert_eq!(got[y * 64 + x], twin[y * 64 + x]);
            }
        }
    }
    let flat = (0..2).all(|b| {
        let v = got[b * 8];
        (0..64).all(|i| got[(i / 8) * 64 + b * 8 + i % 8] == v)
    });
    assert!(flat, "a block of the damaged interval should show only its DC");
}

#[test]
fn progressive_agrees_with_the_dev_reference_decoder() {
    for (i, smp) in [[(1, 1), (1, 1), (1, 1)], [(2, 2), (1, 1), (1, 1)]].iter().enumerate() {
        for restart in [0u16, 4] {
            let s = Spec { hv: smp.to_vec(), seed: i as u64, kind: 2, restart, ..Spec::new(45, 33, Color::Jfif) };
            let e = encode(&s);
            for script in [std_script(&s), random_script(&s, 7 + i as u64)] {
                let f = prog_file(&s, &e, &script, 0).file;
                let ours = jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster.to_bytes();
                let theirs = image::load_from_memory_with_format(&f, image::ImageFormat::Jpeg).unwrap().to_rgb8();
                let theirs = theirs.into_raw();
                assert_eq!(ours.len(), theirs.len());
                let worst = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
                let mean = ours.iter().zip(&theirs).map(|(a, b)| (*a as i32 - *b as i32).abs()).sum::<i32>() as f64
                    / ours.len() as f64;
                assert!(worst <= 3 && mean <= 0.3, "worst {worst}, mean {mean}");
            }
        }
    }
}

// ---------------------------------------------------------------- lossless files

/// A lossless file and the samples the decoder must give back: per component (samples shifted left by the point
/// transform, padded to whole MCUs, row width).
struct LEnc {
    file: Vec<u8>,
    planes: Vec<(Vec<i32>, usize)>,
    /// Where each scan's entropy-coded data starts.
    scans: Vec<usize>,
}

/// The segments that mark the spec's colour.
fn colour_segments(s: &Spec, f: &mut Vec<u8>) {
    let m = match s.color {
        Color::Jfif => Some(jfif(1, 72, 72)),
        Color::RgbApp14 | Color::CmykApp14 => Some(app14(0)),
        Color::Ycck => Some(app14(2)),
        _ => None,
    };
    if let Some((m, b)) = m {
        seg(f, m, &b);
    }
}

/// Writes the spec's image as a lossless file with this predictor (1 to 7) and point transform.
fn encode_lossless(s: &Spec, pred: u8, pt: u8) -> LEnc {
    let g = geo(s);
    let pl = planes(s, &g);
    let (mcux, mcuy) = (s.w.div_ceil(g.hmax), s.h.div_ceil(g.vmax));
    let dims: Vec<(usize, usize, usize, usize)> =
        g.c.iter().zip(&s.hv).map(|(&(cw, ch, _, _), &(h, v))| (cw, ch, mcux * h, mcuy * v)).collect();
    let vals: Vec<Vec<i32>> = dims
        .iter()
        .enumerate()
        .map(|(ci, &(cw, ch, bw, bh))| {
            let mut b = vec![0; bw * bh];
            for y in 0..bh {
                for x in 0..bw {
                    b[y * bw + x] = pl[ci][y.min(ch - 1) * cw + x.min(cw - 1)] >> pt;
                }
            }
            b
        })
        .collect();
    let n = s.color.comps();
    let nt = if n == 1 { 1 } else { 2 };
    let tq = |ci: usize| if ci == 0 { 0 } else { nt - 1 };
    let ids: Vec<u8> = match s.color {
        Color::RgbIds => b"RGB".to_vec(),
        _ => (1..=n as u8).collect(),
    };
    let mut f = vec![0xFF, 0xD8];
    colour_segments(s, &mut f);
    for (m, b) in &s.pre {
        seg(&mut f, *m, b);
    }
    let mut sof = vec![s.precision];
    sof.extend((s.h as u16).to_be_bytes());
    sof.extend((s.w as u16).to_be_bytes());
    sof.push(n as u8);
    for ci in 0..n {
        sof.extend([ids[ci], (s.hv[ci].0 << 4 | s.hv[ci].1) as u8, 0]);
    }
    seg(&mut f, 0xC3, &sof);
    if s.restart > 0 {
        seg(&mut f, 0xDD, &s.restart.to_be_bytes());
    }
    let units: usize = s.hv.iter().map(|&(h, v)| h * v).sum();
    let groups: Vec<Vec<usize>> =
        if s.interleave && n > 1 && units <= 10 { vec![(0..n).collect()] } else { (0..n).map(|c| vec![c]).collect() };
    let mut scans = Vec::new();
    for grp in groups {
        // the MCUs: lists of (component, x, y)
        let mut mcus: Vec<Vec<(usize, usize, usize)>> = Vec::new();
        if grp.len() == 1 {
            let (cw, ch, _, _) = dims[grp[0]];
            for y in 0..ch {
                for x in 0..cw {
                    mcus.push(vec![(grp[0], x, y)]);
                }
            }
        } else {
            for my in 0..mcuy {
                for mx in 0..mcux {
                    let mut m = Vec::new();
                    for &ci in &grp {
                        let (h, v) = s.hv[ci];
                        for y in 0..v {
                            for x in 0..h {
                                m.push((ci, mx * h + x, my * v + y));
                            }
                        }
                    }
                    mcus.push(m);
                }
            }
        }
        let ri = s.restart as usize;
        let mut syms: Vec<Vec<Sym>> = Vec::new();
        let mut freq = [[0u64; 256]; 2];
        let mut start = 0;
        for (k, m) in mcus.iter().enumerate() {
            if ri > 0 && k.is_multiple_of(ri) {
                start = k;
            }
            let mut out = Vec::new();
            for &(ci, x, y) in m {
                let &(_, x0, y0) = mcus[start].iter().find(|e| e.0 == ci).unwrap();
                let bw = dims[ci].2;
                let at = |xx: usize, yy: usize| vals[ci][yy * bw + xx];
                let px = if (x, y) == (x0, y0) {
                    1 << (s.precision - pt - 1)
                } else if y == y0 {
                    at(x - 1, y)
                } else if x == 0 {
                    at(x, y - 1)
                } else {
                    let (ra, rb, rc) = (at(x - 1, y), at(x, y - 1), at(x - 1, y - 1));
                    match pred {
                        1 => ra,
                        2 => rb,
                        3 => rc,
                        4 => ra + rb - rc,
                        5 => ra + ((rb - rc) >> 1),
                        6 => rb + ((ra - rc) >> 1),
                        _ => (ra + rb) >> 1,
                    }
                };
                let mut d = (at(x, y) - px).rem_euclid(65536);
                if d > 32768 {
                    d -= 65536;
                }
                let (sym, b, l) = if d == 32768 {
                    (16u8, 0, 0)
                } else {
                    let sz = size_of(d);
                    (sz as u8, bits_of(d, sz), sz)
                };
                freq[tq(ci)][sym as usize] += 1;
                out.push((tq(ci), false, sym, b, l));
            }
            syms.push(out);
        }
        let mut tabs = vec![vec![(0u32, 0u32); 256]; 2];
        let mut dht = Vec::new();
        for t in 0..nt {
            if grp.iter().any(|&c| tq(c) == t) {
                let (counts, vals) = build_table(&freq[t]);
                tabs[t] = codes(&counts, &vals);
                dht.push(t as u8);
                dht.extend(counts);
                dht.extend(vals);
            }
        }
        seg(&mut f, 0xC4, &dht);
        let mut sos = vec![grp.len() as u8];
        for &ci in &grp {
            sos.extend([ids[ci], (tq(ci) << 4) as u8]);
        }
        sos.extend([pred, 0, pt]);
        seg(&mut f, 0xDA, &sos);
        scans.push(f.len());
        let mut w = BitW { out: Vec::new(), acc: 0, n: 0 };
        for (i, m) in syms.iter().enumerate() {
            if ri > 0 && i > 0 && i.is_multiple_of(ri) {
                w.flush();
                w.out.extend([0xFF, 0xD0 + ((i / ri - 1) % 8) as u8]);
            }
            for &(t, _, sym, b, l) in m {
                let (c, cl) = tabs[t][sym as usize];
                assert!(cl > 0, "symbol {sym} has no code");
                w.put(c, cl);
                w.put(b, l);
            }
        }
        w.flush();
        f.extend(w.out);
    }
    f.extend([0xFF, 0xD9]);
    let planes = vals.iter().zip(&dims).map(|(v, d)| (v.iter().map(|&x| x << pt).collect(), d.2)).collect();
    LEnc { file: f, planes, scans }
}

/// Encodes, decodes and compares with the exact samples (YCbCr within 3); returns the file.
fn check_lossless(s: &Spec, pred: u8, pt: u8, nearest: bool) -> LEnc {
    let e = encode_lossless(s, pred, pt);
    let o = DecodeOptions { upsampling: if nearest { Upsampling::Nearest } else { Upsampling::Linear }, ..opts_keep() };
    let d = jpeg::decode(&e.file, &o).unwrap_or_else(|err| panic!("{s:?} {pred} {pt}: {err}"));
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!((d.header.process, d.header.precision), (Process::Lossless, s.precision));
    let depth = if s.precision <= 8 { Depth::U8 } else { Depth::U16 };
    assert_eq!(d.raster.format().depth, depth);
    let bits = s.precision - pt;
    let full = if s.precision <= 8 { 8 } else { 16 };
    let ink = matches!(s.color, Color::CmykApp14 | Color::CmykPlain | Color::Ycck);
    let sig = if bits != full && !ink { Some([bits, bits, bits, 0]) } else { None };
    assert_eq!(d.meta.significant_bits, sig, "{s:?}");
    let (want, ch) = compose(s, &geo(s), &e.planes, nearest);
    assert_eq!(d.raster.format().mode.channels(), ch);
    let got = samples(&d.raster, s.precision);
    let tol = if matches!(s.color, Color::Jfif | Color::Plain | Color::Ycck) { 3 } else { 0 };
    let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).max().unwrap();
    assert!(worst <= tol, "{s:?} {pred} {pt}: worst difference {worst}");
    e
}

#[test]
fn lossless_files_decode_exactly() {
    let mut k = 0u64;
    for color in COLORS {
        for precision in [2u8, 7, 8, 9, 12, 16] {
            for pred in 1..=7u8 {
                let n = color.comps();
                let hv = if k.is_multiple_of(2) {
                    vec![(1, 1); n]
                } else {
                    (0..n).map(|c| if c == 0 || c == 3 { (2, 1 + (k % 3) as usize % 2) } else { (1, 1) }).collect()
                };
                let s = Spec {
                    hv,
                    precision,
                    restart: (k % 4) as u16 * 3,
                    interleave: !k.is_multiple_of(5),
                    seed: k,
                    kind: (k % 3) as u32,
                    ..Spec::new(23, 13, color)
                };
                check_lossless(&s, pred, (k % 3) as u8 % (precision - 1), !k.is_multiple_of(2));
                k += 1;
            }
        }
    }
    // whole-row restart intervals, the case encoders write
    let s = Spec { restart: 23, seed: 3, ..Spec::new(23, 13, Color::Grey) };
    check_lossless(&s, 6, 0, false);
    let s = Spec { restart: 12 * 2, interleave: true, seed: 4, ..Spec::new(23, 13, Color::RgbIds) };
    check_lossless(&s, 7, 2, false);
}

fn random_lossless(s: Spec, pred: u8, pt_seed: u8, nearest: bool, sizes: Vec<usize>) {
    let pt = pt_seed % s.precision;
    let e = check_lossless(&s, pred, pt, nearest);
    let o = DecodeOptions::default();
    same(&jpeg::decode(&e.file, &o), &pieces_with_snapshots(&e.file, &sizes, &o));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_lossless_files_decode_exactly(w in 1..40usize, h in 1..40usize, ci in 0..8usize,
                                            hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                            precision in 2..=16u8, pred in 1..=7u8, pt_seed: u8, interleave: bool,
                                            restart in 0..6u16, seed: u64, kind in 0..3u32, nearest: bool,
                                            sizes in prop::collection::vec(1..300usize, 1..4)) {
        let color = COLORS[ci];
        let hv = hv[..color.comps()].to_vec();
        let s = Spec { hv, precision, interleave, restart, seed, kind, ..Spec::new(w, h, color) };
        random_lossless(s, pred, pt_seed, nearest, sizes);
    }
}

#[test]
fn damaged_lossless_intervals_are_mid_grey() {
    let s = Spec { restart: 20, seed: 5, kind: 1, ..Spec::new(20, 6, Color::Grey) };
    let e = encode_lossless(&s, 4, 0);
    let st = e.scans[0];
    let r0 = find(&e.file[st..], &[0xFF, 0xD0]) + st;
    let r1 = find(&e.file[st..], &[0xFF, 0xD1]) + st;
    // the second interval's data goes missing; its restart marker stays
    let f = [&e.file[..r0 + 2], &e.file[r1..]].concat();
    assert_eq!(err_msg(&f), "the scan data ends early");
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    let d = jpeg::decode(&f, &o).unwrap();
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    assert_eq!(d.warnings[0].message, "the scan data ends early; the damaged blocks were skipped");
    let got = samples(&d.raster, 8);
    for y in 0..6 {
        for x in 0..20 {
            let want = if y == 1 { 128 } else { e.planes[0].0[y * 20 + x] };
            assert_eq!(got[y * 20 + x], want, "({x}, {y})");
        }
    }
    same(&jpeg::decode(&f, &o), &in_pieces(&f, &[1, 7, 64], &o));
    same(&jpeg::decode(&f, &o), &pieces_with_snapshots(&f, &[3, 50], &o));
}

#[test]
fn lossless_problems() {
    let s = Spec { seed: 2, kind: 1, ..Spec::new(9, 7, Color::Grey) };
    let e = encode_lossless(&s, 1, 0);
    let f = e.file.clone();
    let with = |i: usize, v: u8| {
        let mut g = f.clone();
        g[i] = v;
        g
    };
    let sos = find(&f, &[0xFF, 0xDA]);
    assert_eq!(err_msg(&with(sos + 7, 0)), "predictor 0 is only for hierarchical files");
    assert_eq!(err_msg(&with(sos + 7, 8)), "predictor 8 is not valid");
    assert_eq!(err_msg(&with(sos + 8, 1)), "a lossless scan's Se must be 0");
    assert_eq!(err_msg(&with(sos + 9, 8)), "point transform 8 is not valid for 8-bit precision");
    let e2 = err_of(&with(sos + 7, 8));
    assert_eq!(e2.offset, Some(sos as u64));
    // Ah is ignored, with a warning (an error when strict)
    let g = with(sos + 9, 0x10);
    let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.warnings[0].message, "a lossless scan's Ah is not 0 (ignored)");
    assert_eq!(d.raster, jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster);
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, "a lossless scan's Ah is not 0 (ignored)");
    let sof = find(&f, &[0xFF, 0xC3]);
    assert_eq!(err_msg(&with(sof + 4, 1)), "1-bit precision is not supported for lossless JPEG (2 to 16 bits)");
    assert_eq!(err_msg(&with(sof + 4, 17)), "17-bit precision is not supported for lossless JPEG (2 to 16 bits)");
    assert_eq!(err_msg(&with(sof + 1, 0xCB)), "arithmetic-coded JPEG is not supported yet");
    assert_eq!(jpeg::probe(&f).unwrap().process, Process::Lossless);
    // a difference category past 16: the first sample's symbol renamed in the table
    let s0 = size_of(e.planes[0].0[0] - 128) as u8;
    let dht = find(&f, &[0xFF, 0xC4]);
    let nvals: usize = f[dht + 5..dht + 21].iter().map(|&c| c as usize).sum();
    let vi = (dht + 21..dht + 21 + nvals).find(|&i| f[i] == s0).unwrap();
    let g = with(vi, 17);
    assert_eq!(err_msg(&g), "bad lossless difference category 17");
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    let d = jpeg::decode(&g, &o).unwrap();
    assert_eq!(d.warnings[0].message, "bad lossless difference category 17; the damaged blocks were skipped");
    assert!(d.raster.to_bytes().iter().all(|&v| v == 128));
    // 8-bit data read as 2-bit: the samples overflow and are clamped, reported once
    let g = with(sof + 4, 2);
    let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
    let msgs: Vec<_> = d.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(msgs, ["lossless samples out of range were clamped"]);
    assert!(samples(&d.raster, 2).iter().all(|&v| v <= 3));
    assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, "lossless samples out of range were clamped");
}

#[test]
fn lossless_sixteen_bit_extremes() {
    // random 16-bit samples: differences near +-32768 and prediction that wraps
    let mut s = Spec { seed: 9, kind: 1, ..Spec::new(17, 5, Color::Grey) };
    s.precision = 16;
    for pred in 1..=7 {
        check_lossless(&s, pred, 0, false);
        check_lossless(&s, pred, 15, false);
    }
}

// ---------------------------------------------------------------- DNL markers and scaled output

/// The offset of the first segment whose marker `want` accepts, walking the segments from SOI.
fn seg_walk(f: &[u8], want: impl Fn(u8) -> bool) -> usize {
    let mut i = 2;
    loop {
        assert_eq!(f[i], 0xFF);
        if want(f[i + 1]) {
            return i;
        }
        i += 2 + ((f[i + 2] as usize) << 8 | f[i + 3] as usize);
    }
}

/// Where the first scan's entropy-coded data starts and ends (the next marker that is not a restart marker).
fn first_scan(f: &[u8]) -> (usize, usize) {
    let sos = seg_walk(f, |m| m == 0xDA);
    let start = sos + 2 + ((f[sos + 2] as usize) << 8 | f[sos + 3] as usize);
    let mut i = start;
    while !(f[i] == 0xFF && f[i + 1] != 0 && !(0xD0..=0xD7).contains(&f[i + 1])) {
        i += 1;
    }
    (start, i)
}

/// Where a DNL segment goes, and what it holds.
#[derive(Clone, Copy, Debug)]
enum Dnl {
    /// Right after the first scan, with this height.
    Right(u16),
    /// None at all.
    Absent,
    /// Before the first scan.
    Before,
    /// After the first scan, but behind a comment segment.
    Late(u16),
    /// Right after the first scan, with this body.
    Raw(&'static [u8]),
}

fn dnl_seg(body: &[u8]) -> Vec<u8> {
    [&[0xFF, 0xDC, 0, 2 + body.len() as u8], body].concat()
}

/// The file with its frame header's height set to zero and a DNL segment placed as `d` says.
fn with_dnl(f: &[u8], d: Dnl) -> Vec<u8> {
    let mut g = f.to_vec();
    let sof = seg_walk(&g, |m| (0xC0..=0xC3).contains(&m));
    g[sof + 5..sof + 7].fill(0);
    let end = first_scan(&g).1;
    let (at, seg) = match d {
        Dnl::Right(h) => (end, dnl_seg(&h.to_be_bytes())),
        Dnl::Absent => return g,
        Dnl::Before => (seg_walk(&g, |m| m == 0xDA), dnl_seg(&8u16.to_be_bytes())),
        Dnl::Late(h) => (end, [&[0xFF, 0xFE, 0, 4, b'h', b'i'], dnl_seg(&h.to_be_bytes()).as_slice()].concat()),
        Dnl::Raw(body) => (end, dnl_seg(body)),
    };
    g.splice(at..at, seg);
    g
}

/// A file with its height in a DNL marker decodes exactly as the file itself, whole or in pieces; before the
/// marker the header says 0 and there is no snapshot.
fn check_dnl_twin(f: &[u8], o: &DecodeOptions, sizes: &[usize]) {
    let twin = jpeg::decode(f, o).unwrap();
    let g = with_dnl(f, Dnl::Right(twin.header.height as u16));
    let d = jpeg::decode(&g, o).unwrap_or_else(|e| panic!("{:?}: {e}", twin.header));
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert!(d.raster == twin.raster, "{:?}: the DNL file differs from its twin", twin.header);
    assert_eq!(d.header, twin.header);
    same(&Ok(d), &pieces_with_snapshots(&g, sizes, o));
    let mut dec = JpegDecoder::new(o);
    dec.feed(&g[..first_scan(&g).1]).unwrap();
    assert_eq!(dec.header().unwrap().height, 0);
    assert!(dec.snapshot().unwrap().is_none());
    assert_eq!(jpeg::probe(&g).unwrap().height, 0);
}

#[test]
fn dnl_files_decode_like_their_twins() {
    let samplings: [&[(usize, usize)]; 4] = [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)]];
    let mut k = 0u64;
    for color in [Color::Grey, Color::Jfif, Color::RgbIds, Color::CmykApp14] {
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
                    let o = opts_keep();
                    let sizes = [1 + (k % 50) as usize, 97, 300];
                    let e = encode(&s);
                    check_dnl_twin(&e.file, &o, &sizes);
                    check_dnl_twin(&prog_file(&s, &e, &std_script(&s), 0).file, &o, &sizes);
                    let ls = Spec { precision: 2 + (k % 15) as u8, ..s.clone() };
                    let pt = (k % 3) as u8 % (ls.precision - 1);
                    check_dnl_twin(&encode_lossless(&ls, 1 + (k % 7) as u8, pt).file, &o, &sizes);
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_dnl_files_decode_like_their_twins(w in 1..40usize, h in 1..40usize, ci in 0..8usize,
                                                hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                                kind in 0..3u8, restart in 0..6u16, seed: u64,
                                                sizes in prop::collection::vec(1..300usize, 1..4)) {
        random_dnl(w, h, ci, hv, kind, restart, seed, sizes);
    }
}

#[allow(clippy::too_many_arguments)]
fn random_dnl(
    w: usize,
    h: usize,
    ci: usize,
    hv: Vec<(usize, usize)>,
    kind: u8,
    restart: u16,
    seed: u64,
    sizes: Vec<usize>,
) {
    let s = prog_case(w, h, ci, hv, seed.is_multiple_of(2), restart, seed);
    let f = match kind {
        0 => encode(&s).file,
        1 => prog_file(&s, &encode(&s), &random_script(&s, seed), 0).file,
        _ => {
            let s = Spec { precision: 2 + (seed % 15) as u8, ..s };
            let pt = (seed % 4) as u8 % (s.precision - 1);
            encode_lossless(&s, 1 + (seed % 7) as u8, pt).file
        }
    };
    check_dnl_twin(&f, &DecodeOptions::default(), &sizes);
}

fn partial() -> DecodeOptions {
    DecodeOptions { allow_partial: true, ..DecodeOptions::default() }
}

fn warning_messages(d: &jpeg::Decoded) -> Vec<String> {
    d.warnings.iter().map(|w| w.message.clone()).collect()
}

#[test]
fn dnl_problems() {
    // 30 x 20 grey: three rows of blocks (heights 17 to 24)
    let s = Spec { seed: 9, ..Spec::new(30, 20, Color::Grey) };
    let f = encode(&s).file;
    let twin = jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster.to_bytes();
    let rows_equal = |d: &jpeg::Decoded, n: usize| assert_eq!(d.raster.to_bytes()[..30 * n], twin[..30 * n]);
    let missing = "the frame's height is zero and no DNL marker follows the first scan";

    // no DNL marker: an error, or the decoded rows
    let g = with_dnl(&f, Dnl::Absent);
    let e = err_of(&g);
    assert_eq!(e.message, missing);
    assert_eq!(e.offset, Some(first_scan(&g).1 as u64));
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec![format!("{missing}; the decoded rows were kept")]);
    assert_eq!((d.raster.height(), d.header.height), (24, 24));
    rows_equal(&d, 20);
    // the file ends right after the first scan
    let cut = &g[..first_scan(&g).1];
    let e = err_of(cut);
    assert_eq!((e.message.as_str(), e.offset), (missing, Some(cut.len() as u64)));

    // a height past the decoded rows: an error, or the missing rows mid grey
    let g = with_dnl(&f, Dnl::Right(40));
    let e = err_of(&g);
    assert_eq!(e.message, "the DNL marker's height 40 needs more rows than the first scan decoded (24)");
    assert_eq!(e.offset, Some(first_scan(&g).1 as u64));
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec![format!("{}; the missing rows are mid grey", e.message)]);
    assert_eq!(d.raster.height(), 40);
    rows_equal(&d, 20);
    assert!(d.raster.to_bytes()[30 * 24..].iter().all(|&v| v == 128));

    // a height short of the decoded rows: a warning (error when strict), extra rows dropped
    let g = with_dnl(&f, Dnl::Right(8));
    let d = jpeg::decode(&g, &DecodeOptions::default()).unwrap();
    let short = "the DNL marker's height 8 is short of the decoded rows (17); the extra rows were dropped";
    assert_eq!(warning_messages(&d), vec![short.to_string()]);
    assert_eq!(d.raster.height(), 8);
    rows_equal(&d, 8);
    let strict = DecodeOptions { strict: true, ..DecodeOptions::default() };
    assert_eq!(jpeg::decode(&g, &strict).unwrap_err().message, short);
    // every height that needs three rows is exact
    for h in 17..=24 {
        let d = jpeg::decode(&with_dnl(&f, Dnl::Right(h)), &DecodeOptions::default()).unwrap();
        assert!(d.warnings.is_empty());
        assert_eq!(d.raster.height(), h as u32);
    }

    // bad DNL segments
    assert_eq!(err_of(&with_dnl(&f, Dnl::Before)).message, "the DNL marker must follow the first scan");
    assert_eq!(err_of(&with_dnl(&f, Dnl::Raw(&[0, 20, 0]))).message, "the DNL segment's length is not 4");
    assert_eq!(err_of(&with_dnl(&f, Dnl::Raw(&[0, 0]))).message, "the DNL marker's height is zero");
    // a late DNL: the height was missing where it was due
    let g = with_dnl(&f, Dnl::Late(20));
    assert_eq!(err_of(&g).message, missing);
    let d = jpeg::decode(&g, &partial()).unwrap();
    assert_eq!(
        warning_messages(&d),
        vec![format!("{missing}; the decoded rows were kept"), "unexpected DNL marker".to_string()]
    );
    assert_eq!(d.raster.height(), 24);

    // the rows grow within the limits
    let small = DecodeOptions { limits: Limits { max_height: 16, ..Limits::default() }, ..DecodeOptions::default() };
    let e = jpeg::decode(&with_dnl(&f, Dnl::Right(16)), &small).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);

    // restart intervals of two MCUs (four per row): the data ends at a row start or in the middle of a row
    let s = Spec { restart: 2, seed: 9, ..Spec::new(30, 20, Color::Grey) };
    let g = with_dnl(&encode(&s).file, Dnl::Right(20));
    let (start, end) = first_scan(&g);
    let rst: Vec<usize> = (start..end).filter(|&i| g[i] == 0xFF && (0xD0..=0xD7).contains(&g[i + 1])).collect();
    assert_eq!(rst.len(), 5);
    // the data after the fourth marker (MCU 8, the start of the last row) removed: two rows
    let mut h = g.clone();
    h.drain(rst[3] + 2..end);
    assert_eq!(err_of(&h).message, "the DNL marker's height 20 needs more rows than the first scan decoded (16)");
    // the data after the fifth marker (MCU 10, mid row) removed: damage
    let mut h = g.clone();
    h.drain(rst[4] + 2..end);
    let e = err_of(&h);
    assert_eq!((e.message.as_str(), e.offset), ("the scan data ends early", Some(rst[4] as u64 + 2)));
    let d = jpeg::decode(&h, &partial()).unwrap();
    assert_eq!(warning_messages(&d), vec!["the scan data ends early; the damaged blocks were skipped".to_string()]);
    assert_eq!(d.raster.height(), 20);
    assert_eq!(d.raster.to_bytes()[..30 * 16], twin[..30 * 16]);

    // a height past 65535: a lossless 1-pixel-wide file with 65536 rows of zero differences
    let mut f = vec![0xFF, 0xD8, 0xFF, 0xC3, 0, 11, 8, 0, 0, 0, 1, 1, 1, 0x11, 0];
    f.extend([0xFF, 0xC4, 0, 20, 0x00, 1]);
    f.extend([0u8; 16]);
    f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0x00, 1, 0, 0]);
    let ok_rows = |n: usize| {
        let mut g = f.clone();
        g.extend(vec![0u8; n / 8]);
        g.extend(dnl_seg(&(n as u16).to_be_bytes()));
        g.extend([0xFF, 0xD9]);
        g
    };
    let d = jpeg::decode(&ok_rows(65528), &DecodeOptions::default()).unwrap();
    assert_eq!((d.raster.width(), d.raster.height()), (1, 65528));
    f.extend(vec![0u8; 65536 / 8]);
    f.extend([0xFF, 0xD9]);
    assert_eq!(err_of(&f).message, "the image data goes past 65535 rows");
}

/// The expected samples at a reduced size: the inverse DCT formula with cos((2x + 1) u pi / 2N) over each block's
/// top-left N x N coefficients, then the same upsampling and colour as at full size.
fn scaled_reference(s: &Spec, e: &Enc, n: usize, nearest: bool) -> (Vec<i32>, usize) {
    let g = geo(s);
    let maxv = (1i32 << s.precision) - 1;
    let center = 1 << (s.precision - 1);
    let cosn = |x: usize, u: usize| {
        let c = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
        c / 2.0 * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / (2 * n) as f64).cos()
    };
    let mut planes = Vec::new();
    for (ci, &(_, _, bw, bh)) in g.c.iter().enumerate() {
        let pw = bw * n;
        let mut p = vec![0i32; pw * bh * n];
        for by in 0..bh {
            for bx in 0..bw {
                let deq = |i: usize| (e.coef[ci][(by * bw + bx) * 64 + i] * e.q[ci][i] as i32) as f64;
                for y in 0..n {
                    for x in 0..n {
                        let mut f = 0.0;
                        for v in 0..n {
                            for u in 0..n {
                                f += cosn(x, u) * cosn(y, v) * deq(v * 8 + u);
                            }
                        }
                        // an eighth: the block mean rounded half up, in integers (floats miss at the halves)
                        let v = if n == 1 { (deq(0) as i32 + 4).div_euclid(8) } else { (f + 0.5).floor() as i32 };
                        p[(by * n + y) * pw + bx * n + x] = (v + center).clamp(0, maxv);
                    }
                }
            }
        }
        planes.push((p, pw));
    }
    let red = |v: usize| (v * n).div_ceil(8);
    let s2 = Spec { w: red(s.w), h: red(s.h), ..s.clone() };
    let c = g.c.iter().map(|&(cw, ch, bw, bh)| (red(cw), red(ch), bw, bh)).collect();
    let g2 = Geo { c, ..g };
    compose(&s2, &g2, &planes, nearest)
}

const SCALES: [Scale; 3] = [Scale::Half, Scale::Quarter, Scale::Eighth];

fn check_scaled(s: &Spec, scale: Scale, nearest: bool) {
    let e = encode(s);
    let o = DecodeOptions {
        scale,
        upsampling: if nearest { Upsampling::Nearest } else { Upsampling::Linear },
        ..opts_keep()
    };
    let d = jpeg::decode(&e.file, &o).unwrap_or_else(|err| panic!("{s:?}: {err}"));
    let dv = scale.divisor() as usize;
    assert_eq!((d.raster.width() as usize, d.raster.height() as usize), (s.w.div_ceil(dv), s.h.div_ceil(dv)));
    assert_eq!((d.header.width as usize, d.header.height as usize), (s.w, s.h));
    let (want, ch) = scaled_reference(s, &e, 8 / dv, nearest);
    assert_eq!(d.raster.format().mode.channels(), ch);
    let got = samples(&d.raster, s.precision);
    let ycc = matches!(s.color, Color::Jfif | Color::Plain | Color::Ycck);
    let tol = if ycc {
        3
    } else if scale == Scale::Eighth {
        0
    } else {
        1
    };
    let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).max().unwrap();
    assert!(worst <= tol, "{s:?} {scale:?}: worst difference {worst}");
}

#[test]
fn scaled_output_matches_the_reference() {
    let samplings: [&[(usize, usize)]; 4] = [&[(1, 1)], &[(2, 1), (1, 1)], &[(2, 2), (1, 1)], &[(1, 2), (1, 1)]];
    let mut k = 0u64;
    for color in COLORS {
        for smp in samplings {
            let n = color.comps();
            let hv: Vec<_> =
                (0..n).map(|c| if c == 0 || c == 3 { smp[0] } else { *smp.get(1).unwrap_or(&smp[0]) }).collect();
            for scale in SCALES {
                k += 1;
                let s = Spec {
                    hv: hv.clone(),
                    precision: if k.is_multiple_of(3) { 12 } else { 8 },
                    seed: k,
                    kind: (k % 3) as u32,
                    ..Spec::new(37, 21, color)
                };
                check_scaled(&s, scale, k.is_multiple_of(2));
            }
        }
    }
    // the default is full size, and lossless files ignore the scale
    assert_eq!((Scale::default(), Scale::Full.divisor()), (Scale::Full, 1));
    let s = Spec { seed: 2, ..Spec::new(23, 13, Color::Jfif) };
    let f = encode_lossless(&s, 1, 0).file;
    let full = jpeg::decode(&f, &DecodeOptions::default()).unwrap();
    let small = jpeg::decode(&f, &DecodeOptions { scale: Scale::Eighth, ..DecodeOptions::default() }).unwrap();
    assert!(full.raster == small.raster);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]
    #[test]
    fn random_scaled_files_match_the_reference(w in 1..50usize, h in 1..50usize, ci in 0..8usize,
                                               hv in prop::collection::vec((1..5usize, 1..5usize), 4),
                                               si in 0..3usize, twelve: bool, nearest: bool, seed: u64,
                                               sizes in prop::collection::vec(1..300usize, 1..4)) {
        random_scaled(w, h, ci, hv, SCALES[si], twelve, nearest, seed, sizes);
    }
}

#[allow(clippy::too_many_arguments)]
fn random_scaled(
    w: usize,
    h: usize,
    ci: usize,
    hv: Vec<(usize, usize)>,
    scale: Scale,
    twelve: bool,
    nearest: bool,
    seed: u64,
    sizes: Vec<usize>,
) {
    let s = prog_case(w, h, ci, hv, twelve, (seed % 4) as u16, seed);
    check_scaled(&s, scale, nearest);
    // progressive in pieces, with snapshots, against the whole sequential twin
    let o = DecodeOptions { scale, ..DecodeOptions::default() };
    let e = encode(&s);
    let p = prog_file(&s, &e, &random_script(&s, seed), 0);
    let twin = jpeg::decode(&e.file, &o).unwrap();
    let d = pieces_with_snapshots(&p.file, &sizes, &o).unwrap();
    assert!(d.raster == twin.raster);
}

#[test]
fn scaled_previews_and_orientation() {
    // at an eighth, a progressive file's DC scans already give the final image
    let s = Spec { hv: vec![(2, 2), (1, 1), (1, 1)], seed: 4, ..Spec::new(40, 24, Color::Jfif) };
    let mut script = dc_scans(&s, 0, 0);
    let n_dc = script.len();
    script.extend((0..3).map(|c| ps(&[c], 1, 63, 0, 0)));
    let p = prog_file(&s, &encode(&s), &script, 0);
    let o = DecodeOptions { scale: Scale::Eighth, ..DecodeOptions::default() };
    let full = jpeg::decode(&p.file, &o).unwrap();
    assert_eq!((full.raster.width(), full.raster.height()), (5, 3));
    let mut dec = JpegDecoder::new(&o);
    dec.feed(&p.file[..p.scans[n_dc]]).unwrap();
    assert_eq!(dec.scans_done(), n_dc as u32);
    assert!(dec.snapshot().unwrap().unwrap() == full.raster);
    // the orientation is applied after scaling
    let mut s = Spec { seed: 5, ..Spec::new(40, 24, Color::Grey) };
    let plain = jpeg::decode(&encode(&s).file, &o).unwrap().raster;
    s.pre = vec![(0xE1, [b"Exif\0\0".as_slice(), &tiff(&[(0x0112, 3, 1, 6)], &[])].concat())];
    let turned = jpeg::decode(&encode(&s).file, &o).unwrap().raster;
    assert!(turned == plain.orient(Orientation::Rotate90).unwrap());
}
