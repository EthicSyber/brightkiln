//! The test-side JPEG writer shared by the JPEG tests: sequential, progressive and lossless files, the float
//! reference, and helpers for decoding in pieces.
#![allow(dead_code, unused_imports, clippy::needless_range_loop)]

use brightkiln::imaging::jpeg::{self, CmykOutput, DecodeOptions, JpegColor, JpegDecoder, Process, Scale, Upsampling};
use brightkiln::imaging::{
    Density, DensityUnit, Depth, ErrorKind, ImagingError, Limits, Mode, Orientation, PixelFormat, Raster,
};
use proptest::prelude::*;

pub const ZZ: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54,
    47, 55, 62, 63,
];

pub struct Lcg(pub u64);
impl Lcg {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    pub fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

pub fn cos_table() -> [[f64; 8]; 8] {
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
pub fn fdct(px: &[f64; 64], c: &[[f64; 8]; 8]) -> [f64; 64] {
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
pub fn idct(coef: &[f64; 64], c: &[[f64; 8]; 8]) -> [f64; 64] {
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
pub enum Color {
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
    pub fn comps(self) -> usize {
        match self {
            Color::Grey => 1,
            Color::CmykApp14 | Color::CmykPlain | Color::Ycck => 4,
            _ => 3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub w: usize,
    pub h: usize,
    pub precision: u8,
    pub color: Color,
    /// Sampling factors per component.
    pub hv: Vec<(usize, usize)>,
    pub interleave: bool,
    pub restart: u16,
    pub quality: u32,
    /// The standard tables instead of optimal ones (8-bit only).
    pub std_tables: bool,
    /// Leave out every DHT segment (with `std_tables`).
    pub no_dht: bool,
    /// Extra segments written after SOI.
    pub pre: Vec<(u8, Vec<u8>)>,
    pub seed: u64,
    pub kind: u32,
}

impl Spec {
    pub fn new(w: usize, h: usize, color: Color) -> Spec {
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

pub struct Geo {
    pub hmax: usize,
    pub vmax: usize,
    pub mcux: usize,
    pub mcuy: usize,
    /// Per component: cw, ch, bw, bh.
    pub c: Vec<(usize, usize, usize, usize)>,
}

pub fn geo(s: &Spec) -> Geo {
    let hmax = s.hv.iter().map(|c| c.0).max().unwrap();
    let vmax = s.hv.iter().map(|c| c.1).max().unwrap();
    let mcux = s.w.div_ceil(8 * hmax);
    let mcuy = s.h.div_ceil(8 * vmax);
    let c =
        s.hv.iter().map(|&(h, v)| ((s.w * h).div_ceil(hmax), (s.h * v).div_ceil(vmax), mcux * h, mcuy * v)).collect();
    Geo { hmax, vmax, mcux, mcuy, c }
}

/// Sample planes at each component's own size.
pub fn planes(s: &Spec, g: &Geo) -> Vec<Vec<i32>> {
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

pub fn qtable(s: &Spec, t: usize) -> [u16; 64] {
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
pub type Sym = (usize, bool, u8, u32, u32);

pub struct Enc {
    pub file: Vec<u8>,
    /// Quantized coefficients per component (natural order, bw * bh blocks).
    pub coef: Vec<Vec<i32>>,
    pub q: Vec<[u16; 64]>,
    /// Where each scan's entropy-coded data starts.
    pub scans: Vec<usize>,
}

pub struct BitW {
    pub out: Vec<u8>,
    pub acc: u32,
    pub n: u32,
}

impl BitW {
    pub fn put(&mut self, v: u32, len: u32) {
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
    pub fn byte(&mut self, b: u8) {
        self.out.push(b);
        if b == 0xFF {
            self.out.push(0);
        }
    }
    pub fn flush(&mut self) {
        while self.n != 0 {
            self.put(1, 1);
        }
    }
}

/// Optimal code lengths limited to 16 bits by package-merge, with a dummy symbol of weight zero taking the
/// all-ones code: returns (counts, symbols) for a DHT segment.
pub fn build_table(freq: &[u64; 256]) -> ([u8; 16], Vec<u8>) {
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
pub fn std_table(ac: bool, id: usize) -> ([u8; 16], Vec<u8>) {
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

pub fn codes(counts: &[u8; 16], vals: &[u8]) -> Vec<(u32, u32)> {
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

pub fn size_of(v: i32) -> u32 {
    32 - v.unsigned_abs().leading_zeros()
}

pub fn bits_of(v: i32, s: u32) -> u32 {
    if v >= 0 {
        v as u32
    } else {
        (v - 1) as u32 & ((1 << s) - 1)
    }
}

/// Symbols of one block: (table is AC, symbol, extra bits, extra length).
pub fn block_syms(b: &[i32], pred: &mut i32, out: &mut Vec<(bool, u8, u32, u32)>) {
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

pub fn seg(f: &mut Vec<u8>, m: u8, body: &[u8]) {
    f.extend([0xFF, m]);
    f.extend(((body.len() + 2) as u16).to_be_bytes());
    f.extend(body);
}

pub fn app14(t: u8) -> (u8, Vec<u8>) {
    (0xEE, [b"Adobe".as_slice(), &[0, 100, 0, 0, 0, 0, t]].concat())
}

pub fn jfif(unit: u8, x: u16, y: u16) -> (u8, Vec<u8>) {
    let mut b = b"JFIF\0\x01\x02".to_vec();
    b.push(unit);
    b.extend(x.to_be_bytes());
    b.extend(y.to_be_bytes());
    b.extend([0, 0]);
    (0xE0, b)
}

pub fn encode(s: &Spec) -> Enc {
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

pub fn axis(out: usize, len: usize, f: usize, max: usize) -> Vec<(usize, usize, u32)> {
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
pub fn reference(s: &Spec, e: &Enc, nearest: bool) -> (Vec<i32>, usize) {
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
pub fn compose(s: &Spec, g: &Geo, planes: &[(Vec<i32>, usize)], nearest: bool) -> (Vec<i32>, usize) {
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
pub fn samples(r: &Raster, precision: u8) -> Vec<i32> {
    let b = r.to_bytes();
    if r.format().depth == Depth::U8 {
        assert!(precision <= 8);
        b.iter().map(|&v| (v >> (8 - precision)) as i32).collect()
    } else {
        b.chunks(2).map(|c| (u16::from_ne_bytes([c[0], c[1]]) >> (16 - precision)) as i32).collect()
    }
}

pub fn opts_keep() -> DecodeOptions {
    DecodeOptions { cmyk: CmykOutput::Keep, ..DecodeOptions::default() }
}

pub fn check_against_reference(s: &Spec, nearest: bool) {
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

pub const COLORS: [Color; 8] = [
    Color::Grey,
    Color::Jfif,
    Color::Plain,
    Color::RgbIds,
    Color::RgbApp14,
    Color::CmykApp14,
    Color::CmykPlain,
    Color::Ycck,
];

// ---------------------------------------------------------------- pieces, damage

pub fn in_pieces(f: &[u8], sizes: &[usize], o: &DecodeOptions) -> Result<jpeg::Decoded, ImagingError> {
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

pub fn same(a: &Result<jpeg::Decoded, ImagingError>, b: &Result<jpeg::Decoded, ImagingError>) {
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

pub fn find(f: &[u8], pat: &[u8]) -> usize {
    f.windows(pat.len()).position(|w| w == pat).expect("pattern")
}

pub fn restart_file() -> (Spec, Enc) {
    let s = Spec { restart: 2, seed: 9, kind: 1, ..Spec::new(64, 16, Color::Grey) };
    let e = encode(&s);
    (s, e)
}

/// Blocks (8 x 8 tiles of a grey image) that equal the reference.
pub fn good_blocks(s: &Spec, e: &Enc, r: &Raster) -> Vec<bool> {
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

// ---------------------------------------------------------------- structure

pub fn grey_file() -> Vec<u8> {
    encode(&Spec { seed: 3, ..Spec::new(16, 16, Color::Grey) }).file
}

pub fn err_of(f: &[u8]) -> ImagingError {
    jpeg::decode(f, &DecodeOptions::default()).unwrap_err()
}

// ---------------------------------------------------------------- metadata, colour, header

pub fn tiff(entries: &[(u16, u16, u32, u32)], extra: &[u8]) -> Vec<u8> {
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

// ---------------------------------------------------------------- progressive

/// One progressive scan: components (frame indices), band, successive approximation.
#[derive(Clone, Debug)]
pub struct PScan {
    pub comps: Vec<usize>,
    pub ss: u8,
    pub se: u8,
    pub ah: u8,
    pub al: u8,
}

pub fn ps(comps: &[usize], ss: u8, se: u8, ah: u8, al: u8) -> PScan {
    PScan { comps: comps.to_vec(), ss, se, ah, al }
}

/// An item of a progressive scan: a Huffman symbol (table slot ac * 2 + t) or raw bits.
#[derive(Clone, Copy, Debug)]
pub enum It {
    S(usize, u8),
    B(u32, u32),
}

/// A progressive file and where each scan's data starts.
pub struct Prog {
    pub file: Vec<u8>,
    pub scans: Vec<usize>,
}

/// The sequential file's segments up to its first table or scan, with its SOF turned into SOF2.
pub fn prog_prefix(f: &[u8]) -> (Vec<u8>, Vec<u8>) {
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

pub fn flush_eob(v: &mut Vec<It>, slot: usize, eobrun: &mut u32, pending: &mut Vec<u32>) {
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
pub fn ac_first_block(b: &[i32], sc: &PScan, slot: usize, eobrun: &mut u32, v: &mut Vec<It>) {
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
pub fn ac_refine_block(b: &[i32], sc: &PScan, slot: usize, eobrun: &mut u32, pending: &mut Vec<u32>, v: &mut Vec<It>) {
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
pub fn prog_file(s: &Spec, e: &Enc, script: &[PScan], extra_eob: u32) -> Prog {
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
pub fn can_interleave(s: &Spec) -> bool {
    s.interleave && s.hv.len() > 1 && s.hv.iter().map(|&(h, v)| h * v).sum::<usize>() <= 10
}

/// DC scans over every component: one interleaved scan, or one per component.
pub fn dc_scans(s: &Spec, ah: u8, al: u8) -> Vec<PScan> {
    let n = s.hv.len();
    if can_interleave(s) {
        vec![ps(&(0..n).collect::<Vec<_>>(), 0, 0, ah, al)]
    } else {
        (0..n).map(|c| ps(&[c], 0, 0, ah, al)).collect()
    }
}

/// The usual ten-scan progression (six for one component).
pub fn std_script(s: &Spec) -> Vec<PScan> {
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
pub fn random_script(s: &Spec, seed: u64) -> Vec<PScan> {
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

pub fn check_prog_twin(s: &Spec, script: &[PScan]) {
    let e = encode(s);
    let p = prog_file(s, &e, script, 0);
    let twin = jpeg::decode(&e.file, &opts_keep()).unwrap();
    let d = jpeg::decode(&p.file, &opts_keep()).unwrap_or_else(|err| panic!("{s:?} {script:?}: {err}"));
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!(d.header.process, Process::Progressive);
    assert!(d.raster == twin.raster, "{s:?} {script:?}: progressive and sequential differ");
}

pub fn prog_case(
    w: usize,
    h: usize,
    ci: usize,
    hv: Vec<(usize, usize)>,
    twelve: bool,
    restart: u16,
    seed: u64,
) -> Spec {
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
pub fn pieces_with_snapshots(f: &[u8], sizes: &[usize], o: &DecodeOptions) -> Result<jpeg::Decoded, ImagingError> {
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

pub fn random_prog(s: Spec, script_seed: u64, sizes: Vec<usize>) {
    let script = random_script(&s, script_seed);
    check_prog_twin(&s, &script);
    let p = prog_file(&s, &encode(&s), &script, 0);
    let o = DecodeOptions::default();
    let whole = jpeg::decode(&p.file, &o);
    same(&whole, &pieces_with_snapshots(&p.file, &sizes, &o));
}

pub fn damaged_prog(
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

pub fn err_msg(f: &[u8]) -> String {
    jpeg::decode(f, &DecodeOptions::default()).unwrap_err().message
}

// ---------------------------------------------------------------- lossless files

/// A lossless file and the samples the decoder must give back: per component (samples shifted left by the point
/// transform, padded to whole MCUs, row width).
pub struct LEnc {
    pub file: Vec<u8>,
    pub planes: Vec<(Vec<i32>, usize)>,
    /// Where each scan's entropy-coded data starts.
    pub scans: Vec<usize>,
}

/// The segments that mark the spec's colour.
pub fn colour_segments(s: &Spec, f: &mut Vec<u8>) {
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
pub fn encode_lossless(s: &Spec, pred: u8, pt: u8) -> LEnc {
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
pub fn check_lossless(s: &Spec, pred: u8, pt: u8, nearest: bool) -> LEnc {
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

pub fn random_lossless(s: Spec, pred: u8, pt_seed: u8, nearest: bool, sizes: Vec<usize>) {
    let pt = pt_seed % s.precision;
    let e = check_lossless(&s, pred, pt, nearest);
    let o = DecodeOptions::default();
    same(&jpeg::decode(&e.file, &o), &pieces_with_snapshots(&e.file, &sizes, &o));
}

// ---------------------------------------------------------------- DNL markers and scaled output

/// The offset of the first segment whose marker `want` accepts, walking the segments from SOI.
pub fn seg_walk(f: &[u8], want: impl Fn(u8) -> bool) -> usize {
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
pub fn first_scan(f: &[u8]) -> (usize, usize) {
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
pub enum Dnl {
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

pub fn dnl_seg(body: &[u8]) -> Vec<u8> {
    [&[0xFF, 0xDC, 0, 2 + body.len() as u8], body].concat()
}

/// The file with its frame header's height set to zero and a DNL segment placed as `d` says.
pub fn with_dnl(f: &[u8], d: Dnl) -> Vec<u8> {
    let mut g = f.to_vec();
    let sof = seg_walk(&g, |m| (0xC0..=0xC3).contains(&m) || (0xC9..=0xCB).contains(&m));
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
pub fn check_dnl_twin(f: &[u8], o: &DecodeOptions, sizes: &[usize]) {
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

#[allow(clippy::too_many_arguments)]
pub fn random_dnl(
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

pub fn partial() -> DecodeOptions {
    DecodeOptions { allow_partial: true, ..DecodeOptions::default() }
}

pub fn warning_messages(d: &jpeg::Decoded) -> Vec<String> {
    d.warnings.iter().map(|w| w.message.clone()).collect()
}

/// The expected samples at a reduced size: the inverse DCT formula with cos((2x + 1) u pi / 2N) over each block's
/// top-left N x N coefficients, then the same upsampling and colour as at full size.
pub fn scaled_reference(s: &Spec, e: &Enc, n: usize, nearest: bool) -> (Vec<i32>, usize) {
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

pub const SCALES: [Scale; 3] = [Scale::Half, Scale::Quarter, Scale::Eighth];

pub fn check_scaled(s: &Spec, scale: Scale, nearest: bool) {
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

#[allow(clippy::too_many_arguments)]
pub fn random_scaled(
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

mod arith;
pub use arith::*;
