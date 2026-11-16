//! A test-side VP8L writer (independent of the library's code) that builds lossless WebP streams by hand from the
//! format description (RFC 9649): each transform alone or together in any order, simple and normal prefix codes
//! (code-length runs, the max_symbol field), the colour cache, LZ77 copies with the short distance codes or plain
//! distances, and the meta prefix-code image. [`Stats`] tells what a stream really used, so tests can check the
//! case they mean to exercise came up. Also RIFF, VP8X and ANMF chunk builders.

#![allow(dead_code)]

/// An ARGB image (alpha in the top byte, blue in the low byte), row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
}

impl Img {
    pub fn new(w: u32, h: u32, mut f: impl FnMut(u32, u32) -> u32) -> Img {
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                px.push(f(x, y));
            }
        }
        Img { w, h, px }
    }

    /// The pixels as RGBA bytes.
    pub fn rgba(&self) -> Vec<u8> {
        self.px.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]).collect()
    }

    /// The pixels as RGB bytes.
    pub fn rgb(&self) -> Vec<u8> {
        self.px.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect()
    }
}

/// A small deterministic random number generator.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n
    }
}

/// A photo-like image: smooth gradients with noise, alpha varying when `alpha`.
pub fn photo(w: u32, h: u32, alpha: bool, seed: u64) -> Img {
    let mut r = Rng(seed);
    Img::new(w, h, |x, y| {
        let n = r.below(9);
        let v = |a: u32, b: u32| ((x * a + y * b) / 3 + n) & 0xFF;
        let a = if alpha { (x * 5 + y * 3 + n) & 0xFF } else { 0xFF };
        (a << 24) | (v(3, 1) << 16) | (v(1, 2) << 8) | v(2, 5)
    })
}

/// An image of `n` colours (alpha varying when `alpha`), in blocks with some noise.
pub fn palette_art(w: u32, h: u32, n: u32, alpha: bool, seed: u64) -> Img {
    let mut r = Rng(seed);
    let cols: Vec<u32> = (0..n)
        .map(|_| {
            let c = r.next_u32() & 0xFF_FFFF;
            let a = if alpha { r.below(256) } else { 0xFF };
            (a << 24) | c
        })
        .collect();
    Img::new(w, h, |x, y| cols[((x / 4 + (y / 3) * 7 + r.below(2)) % n) as usize])
}

// ----------------------------------------------------------------------------------------------------------
// bits and prefix codes

/// An LSB-first bit writer.
#[derive(Default)]
pub struct BitW {
    pub out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitW {
    pub fn put(&mut self, v: u32, bits: u32) {
        assert!(bits <= 32 && (v as u64) < (1u64 << bits), "{v} in {bits}");
        self.acc |= (v as u64) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    pub fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
    pub fn bits(&self) -> usize {
        self.out.len() * 8 + self.n as usize
    }
}

/// Huffman code lengths for `freq`, at most `limit` bits (frequencies are halved until the code fits). Unused
/// symbols get 0; a single used symbol gets length 1.
pub fn lengths(freq: &[u32], limit: u32) -> Vec<u8> {
    let used: Vec<usize> = (0..freq.len()).filter(|&i| freq[i] > 0).collect();
    let mut lens = vec![0u8; freq.len()];
    if used.len() <= 1 {
        if let Some(&i) = used.first() {
            lens[i] = 1;
        }
        return lens;
    }
    let mut f: Vec<u64> = freq.iter().map(|&v| v as u64).collect();
    loop {
        // plain Huffman with a sorted list of (weight, node)
        let mut nodes: Vec<(u64, Vec<usize>)> = used.iter().map(|&i| (f[i].max(1), vec![i])).collect();
        let mut depth = vec![0u32; freq.len()];
        while nodes.len() > 1 {
            nodes.sort_by(|a, b| b.0.cmp(&a.0).then(b.1[0].cmp(&a.1[0])));
            let (wa, a) = nodes.pop().unwrap();
            let (wb, b) = nodes.pop().unwrap();
            for &s in a.iter().chain(&b) {
                depth[s] += 1;
            }
            let mut m = a;
            m.extend(b);
            nodes.push((wa + wb, m));
        }
        if used.iter().all(|&i| depth[i] <= limit) {
            for &i in &used {
                lens[i] = depth[i] as u8;
            }
            return lens;
        }
        for v in f.iter_mut() {
            if *v > 0 {
                *v = (*v / 2).max(1);
            }
        }
    }
}

/// Canonical codes for `lens`, bit-reversed for LSB-first writing.
pub fn codes(lens: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    for &l in lens {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0;
    for b in 1..16 {
        code = (code + count[b - 1]) << 1;
        next[b] = code;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            c.reverse_bits() >> (32 - l as u32)
        })
        .collect()
}

/// A prefix code ready to write symbols with.
#[derive(Clone, Debug)]
pub struct Code {
    pub lens: Vec<u8>,
    codes: Vec<u32>,
    /// Exactly one symbol: it takes no bits.
    single: bool,
}

impl Code {
    pub fn new(lens: Vec<u8>) -> Code {
        let single = lens.iter().filter(|&&l| l > 0).count() == 1;
        Code { codes: codes(&lens), lens, single }
    }
    pub fn put(&self, bw: &mut BitW, sym: usize) {
        if self.single {
            assert!(self.lens[sym] > 0, "symbol {sym} is not in the code");
            return;
        }
        assert!(self.lens[sym] > 0, "symbol {sym} is not in the code");
        bw.put(self.codes[sym], self.lens[sym] as u32);
    }
}

/// How the writer writes prefix codes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    /// Simple codes when they fit (one or two symbols below 256), normal ones otherwise.
    #[default]
    Auto,
    /// Always normal codes.
    Normal,
}

const CL_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// What a stream used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub literals: u64,
    pub cache_hits: u64,
    pub copies: u64,
    /// Copies coded with one of the 120 short distance codes.
    pub plane_copies: u64,
    /// Copies coded with a plain distance (code above 120).
    pub far_copies: u64,
    /// Copies whose span overlaps what they copy (distance below the length).
    pub overlapping_copies: u64,
    pub longest_copy: u32,
    pub simple_codes: u64,
    pub normal_codes: u64,
    /// Normal codes with a single symbol (no bits per symbol).
    pub single_normal: u64,
    /// Code-length tokens 16, 17 and 18.
    pub repeats: [u64; 3],
    /// Repeat code 16 used before any non-zero length (repeating the initial 8).
    pub initial_repeats: u64,
    /// Normal codes written with the max_symbol field.
    pub max_symbol: u64,
    /// Predictor modes used (per block).
    pub modes: [u64; 16],
    /// Transforms in stream order (0 predictor, 1 colour, 2 subtract green, 3 colour indexing).
    pub transforms: Vec<u8>,
    /// Prefix-code groups written for the main image, and how many of them are used.
    pub groups: u32,
    pub groups_used: u32,
    /// The colour cache bits of each entropy-coded image written (main image last).
    pub cache_bits: Vec<u32>,
    /// The colour indexing packing (pixels per byte as 1 << wbits).
    pub wbits: Option<u32>,
}

/// Writes `lens` as a normal prefix code (no check that they make a valid code: tests use this for bad codes).
pub fn put_lengths(bw: &mut BitW, lens: &[u8], max_symbol: bool, st: &mut Stats) {
    let toks = cl_tokens(lens, max_symbol, &mut Stats::default());
    // max_symbol counts at least two tokens
    let max_symbol = max_symbol && toks.len() >= 2;
    let toks = cl_tokens(lens, max_symbol, st);
    bw.put(0, 1);
    let mut cfreq = [0u32; 19];
    for t in &toks {
        cfreq[t.0] += 1;
    }
    for t in &toks {
        if t.0 >= 16 {
            st.repeats[t.0 - 16] += 1;
        }
    }
    let clens = lengths(&cfreq, 7);
    let n = (CL_ORDER.iter().rposition(|&s| clens[s] > 0).unwrap() + 1).max(4);
    bw.put(n as u32 - 4, 4);
    for &s in &CL_ORDER[..n] {
        bw.put(clens[s] as u32, 3);
    }
    let clc = Code::new(clens);
    if max_symbol {
        st.max_symbol += 1;
        bw.put(1, 1);
        let m = toks.len() as u32;
        let k = (0..8).find(|&k| (m - 2) < (1u32 << (2 + 2 * k))).unwrap();
        bw.put(k, 3);
        bw.put(m - 2, 2 + 2 * k);
    } else {
        bw.put(0, 1);
    }
    for t in toks {
        clc.put(bw, t.0);
        bw.put(t.2, t.1);
    }
}

/// The code-length tokens (symbol, extra bits, extra value) of `lens`.
fn cl_tokens(lens: &[u8], max_symbol: bool, st: &mut Stats) -> Vec<(usize, u32, u32)> {
    let mut toks: Vec<(usize, u32, u32)> = Vec::new();
    let end = if max_symbol { lens.iter().rposition(|&l| l > 0).map_or(0, |i| i + 1) } else { lens.len() };
    let mut prev = 8u8;
    let mut i = 0;
    let mut any_nonzero = false;
    while i < end {
        let l = lens[i];
        let mut run = 1;
        while i + run < end && lens[i + run] == l {
            run += 1;
        }
        if l == 0 && run >= 3 {
            let n = run.min(138);
            if n >= 11 {
                toks.push((18, 7, n as u32 - 11));
            } else {
                toks.push((17, 3, n as u32 - 3));
            }
            i += n;
            continue;
        }
        if l != 0 && l == prev && run >= 3 {
            let n = run.min(6);
            if !any_nonzero {
                st.initial_repeats += 1;
            }
            toks.push((16, 2, n as u32 - 3));
            i += n;
            continue;
        }
        toks.push((l as usize, 0, 0));
        if l != 0 {
            prev = l;
            any_nonzero = true;
        }
        i += 1;
    }
    toks
}

/// Writes one prefix code (its lengths) and returns it.
pub fn write_code(bw: &mut BitW, freq: &[u32], form: Form, max_symbol: bool, st: &mut Stats) -> Code {
    let mut lens = lengths(freq, 15);
    let used: Vec<usize> = (0..lens.len()).filter(|&i| lens[i] > 0).collect();
    if used.is_empty() {
        // a code nothing uses must still be valid: one symbol
        lens[0] = 1;
    }
    let used: Vec<usize> = (0..lens.len()).filter(|&i| lens[i] > 0).collect();
    if form == Form::Auto && used.len() <= 2 && used.iter().all(|&s| s < 256) {
        st.simple_codes += 1;
        bw.put(1, 1);
        bw.put(used.len() as u32 - 1, 1);
        let s0 = used[0] as u32;
        if s0 < 2 {
            bw.put(0, 1);
            bw.put(s0, 1);
        } else {
            bw.put(1, 1);
            bw.put(s0, 8);
        }
        if used.len() == 2 {
            bw.put(used[1] as u32, 8);
        }
        return Code::new(lens);
    }
    st.normal_codes += 1;
    if used.len() == 1 {
        st.single_normal += 1;
    }
    put_lengths(bw, &lens, max_symbol, st);
    Code::new(lens)
}

// ----------------------------------------------------------------------------------------------------------
// entropy-coded images

/// How LZ77 copies are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lz {
    /// No copies.
    None,
    /// Greedy matches against the last `window` pixels (checking up to `tries` earlier positions with the same
    /// colour pair, the pixel to the left and the pixel above), at least `min` pixels long.
    Greedy { window: usize, tries: usize, min: usize },
}

/// Options for one entropy-coded image.
#[derive(Clone, Copy, Debug)]
pub struct Entropy {
    pub cache_bits: u32,
    pub lz: Lz,
    /// Use the 120 short distance codes when a distance has one.
    pub plane: bool,
    pub form: Form,
    /// Write normal codes with the max_symbol field.
    pub max_symbol: bool,
}

impl Default for Entropy {
    fn default() -> Self {
        Entropy {
            cache_bits: 0,
            lz: Lz::Greedy { window: 4096, tries: 8, min: 3 },
            plane: true,
            form: Form::Auto,
            max_symbol: false,
        }
    }
}

/// The meta prefix-code image: groups by blocks of `1 << bits`, block (bx, by) using group
/// `index[(bx + 3 * by) % index.len()]` (indices may skip numbers: those groups are written but unused).
#[derive(Clone, Debug)]
pub struct Groups {
    pub bits: u32,
    pub index: Vec<u32>,
}

const PLANE: [(i32, i32); 120] = [
    (0, 1),
    (1, 0),
    (1, 1),
    (-1, 1),
    (0, 2),
    (2, 0),
    (1, 2),
    (-1, 2),
    (2, 1),
    (-2, 1),
    (2, 2),
    (-2, 2),
    (0, 3),
    (3, 0),
    (1, 3),
    (-1, 3),
    (3, 1),
    (-3, 1),
    (2, 3),
    (-2, 3),
    (3, 2),
    (-3, 2),
    (0, 4),
    (4, 0),
    (1, 4),
    (-1, 4),
    (4, 1),
    (-4, 1),
    (3, 3),
    (-3, 3),
    (2, 4),
    (-2, 4),
    (4, 2),
    (-4, 2),
    (0, 5),
    (3, 4),
    (-3, 4),
    (4, 3),
    (-4, 3),
    (5, 0),
    (1, 5),
    (-1, 5),
    (5, 1),
    (-5, 1),
    (2, 5),
    (-2, 5),
    (5, 2),
    (-5, 2),
    (4, 4),
    (-4, 4),
    (3, 5),
    (-3, 5),
    (5, 3),
    (-5, 3),
    (0, 6),
    (6, 0),
    (1, 6),
    (-1, 6),
    (6, 1),
    (-6, 1),
    (2, 6),
    (-2, 6),
    (6, 2),
    (-6, 2),
    (4, 5),
    (-4, 5),
    (5, 4),
    (-5, 4),
    (3, 6),
    (-3, 6),
    (6, 3),
    (-6, 3),
    (0, 7),
    (7, 0),
    (1, 7),
    (-1, 7),
    (5, 5),
    (-5, 5),
    (7, 1),
    (-7, 1),
    (4, 6),
    (-4, 6),
    (6, 4),
    (-6, 4),
    (2, 7),
    (-2, 7),
    (7, 2),
    (-7, 2),
    (3, 7),
    (-3, 7),
    (7, 3),
    (-7, 3),
    (5, 6),
    (-5, 6),
    (6, 5),
    (-6, 5),
    (8, 0),
    (4, 7),
    (-4, 7),
    (7, 4),
    (-7, 4),
    (8, 1),
    (8, 2),
    (6, 6),
    (-6, 6),
    (8, 3),
    (5, 7),
    (-5, 7),
    (7, 5),
    (-7, 5),
    (8, 4),
    (6, 7),
    (-6, 7),
    (7, 6),
    (-7, 6),
    (8, 5),
    (7, 7),
    (-7, 7),
    (8, 6),
    (8, 7),
];

/// A length or distance value as (prefix symbol, extra bits, extra value).
pub fn prefix(v: u32) -> (usize, u32, u32) {
    assert!(v >= 1);
    if v <= 4 {
        return (v as usize - 1, 0, 0);
    }
    let d = v - 1;
    let hb = 31 - d.leading_zeros();
    let second = (d >> (hb - 1)) & 1;
    let extra = hb - 1;
    ((2 * hb + second) as usize, extra, d & ((1 << extra) - 1))
}

enum Tok {
    Lit(u32),
    Cache(u32),
    Copy { len: u32, code: u32 },
}

fn hash(px: u32, bits: u32) -> u32 {
    px.wrapping_mul(0x1e35_a7bd) >> (32 - bits)
}

/// The distance code of `dist` in an image `w` wide.
fn dist_code(dist: usize, w: usize, plane: bool) -> u32 {
    if plane {
        for (i, &(dx, dy)) in PLANE.iter().enumerate() {
            let d = (dy as i64 * w as i64 + dx as i64).max(1);
            if d == dist as i64 {
                return i as u32 + 1;
            }
        }
    }
    dist as u32 + 120
}

fn tokens(px: &[u32], w: usize, e: &Entropy) -> Vec<(usize, Tok)> {
    const HBITS: u32 = 18;
    let mut out = Vec::new();
    let mut cache = vec![0u32; if e.cache_bits > 0 { 1 << e.cache_bits } else { 0 }];
    // hash chains over pixel pairs: the last position of each hash, and each position's previous one (+1; 0 none)
    let mut head = vec![0u32; 1 << HBITS];
    let mut prev = vec![0u32; px.len()];
    let pair = |q: usize| {
        (((px[q] as u64) << 32 | px[q + 1] as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - HBITS)) as usize
    };
    let mut p = 0;
    while p < px.len() {
        let mut best = (0usize, 0usize);
        if let Lz::Greedy { window, tries, min } = e.lz {
            let mut cands: Vec<usize> = vec![1, w];
            if p + 1 < px.len() {
                let mut q = head[pair(p)] as usize;
                for _ in 0..tries {
                    if q == 0 {
                        break;
                    }
                    cands.push(p - (q - 1));
                    q = prev[q - 1] as usize;
                }
            }
            for d in cands {
                if d == 0 || d > p || d > window {
                    continue;
                }
                let mut l = 0;
                while p + l < px.len() && l < 4096 && px[p + l] == px[p + l - d] {
                    l += 1;
                }
                if l >= min && l > best.0 {
                    best = (l, d);
                }
            }
        }
        let n = if best.0 > 0 {
            out.push((p, Tok::Copy { len: best.0 as u32, code: dist_code(best.1, w, e.plane) }));
            best.0
        } else if e.cache_bits > 0 && cache[hash(px[p], e.cache_bits) as usize] == px[p] {
            out.push((p, Tok::Cache(hash(px[p], e.cache_bits))));
            1
        } else {
            out.push((p, Tok::Lit(px[p])));
            1
        };
        for q in p..p + n {
            if e.cache_bits > 0 {
                cache[hash(px[q], e.cache_bits) as usize] = px[q];
            }
            if q + 1 < px.len() {
                let hq = pair(q);
                prev[q] = head[hq];
                head[hq] = q as u32 + 1;
            }
        }
        p += n;
    }
    out
}

/// Writes an entropy-coded image: the colour cache info, for the main image (`main`) the meta prefix-code bit
/// and image, the prefix codes and the pixels.
pub fn write_image(
    bw: &mut BitW,
    px: &[u32],
    w: usize,
    e: &Entropy,
    main: Option<Option<&Groups>>,
    sub: &Entropy,
    st: &mut Stats,
) {
    let h = px.len() / w;
    if e.cache_bits > 0 {
        bw.put(1, 1);
        bw.put(e.cache_bits, 4);
    } else {
        bw.put(0, 1);
    }
    st.cache_bits.push(e.cache_bits);
    // which group each pixel uses
    let mut ngroups = 1usize;
    let mut group_of: Box<dyn Fn(usize) -> usize> = Box::new(|_| 0);
    match main {
        Some(Some(g)) => {
            bw.put(1, 1);
            bw.put(g.bits - 2, 3);
            let mw = w.div_ceil(1 << g.bits);
            let mh = h.div_ceil(1 << g.bits);
            let map: Vec<u32> = (0..mw * mh).map(|i| g.index[(i % mw + 3 * (i / mw)) % g.index.len()]).collect();
            ngroups = *map.iter().max().unwrap() as usize + 1;
            let mut used = vec![false; ngroups];
            for &v in &map {
                used[v as usize] = true;
            }
            st.groups = ngroups as u32;
            st.groups_used = used.iter().filter(|&&u| u).count() as u32;
            let meta: Vec<u32> = map.iter().map(|&v| 0xFF00_0000 | (v << 8)).collect();
            let mut s2 = Stats::default();
            write_image(bw, &meta, mw, sub, None, sub, &mut s2);
            let bits = g.bits;
            group_of = Box::new(move |p| map[((p / w) >> bits) * mw + ((p % w) >> bits)] as usize);
        }
        Some(None) => {
            bw.put(0, 1);
            st.groups = 1;
            st.groups_used = 1;
        }
        None => {}
    }
    let toks = tokens(px, w, e);
    let green_n = 256 + 24 + if e.cache_bits > 0 { 1 << e.cache_bits } else { 0 };
    let sizes = [green_n, 256, 256, 256, 40];
    let mut freq: Vec<[Vec<u32>; 5]> = (0..ngroups).map(|_| sizes.map(|n| vec![0u32; n])).collect();
    for (p, t) in &toks {
        let f = &mut freq[group_of(*p)];
        match *t {
            Tok::Lit(v) => {
                f[0][((v >> 8) & 0xFF) as usize] += 1;
                f[1][((v >> 16) & 0xFF) as usize] += 1;
                f[2][(v & 0xFF) as usize] += 1;
                f[3][(v >> 24) as usize] += 1;
            }
            Tok::Cache(k) => f[0][280 + k as usize] += 1,
            Tok::Copy { len, code } => {
                f[0][256 + prefix(len).0] += 1;
                f[4][prefix(code).0] += 1;
            }
        }
    }
    let codes: Vec<Vec<Code>> =
        freq.iter().map(|g| g.iter().map(|f| write_code(bw, f, e.form, e.max_symbol, st)).collect()).collect();
    for (p, t) in &toks {
        let c = &codes[group_of(*p)];
        match *t {
            Tok::Lit(v) => {
                st.literals += 1;
                c[0].put(bw, ((v >> 8) & 0xFF) as usize);
                c[1].put(bw, ((v >> 16) & 0xFF) as usize);
                c[2].put(bw, (v & 0xFF) as usize);
                c[3].put(bw, (v >> 24) as usize);
            }
            Tok::Cache(k) => {
                st.cache_hits += 1;
                c[0].put(bw, 280 + k as usize);
            }
            Tok::Copy { len, code } => {
                st.copies += 1;
                st.longest_copy = st.longest_copy.max(len);
                if code <= 120 {
                    st.plane_copies += 1;
                } else {
                    st.far_copies += 1;
                }
                let dist = if code > 120 {
                    code as usize - 120
                } else {
                    let (dx, dy) = PLANE[code as usize - 1];
                    (dy as i64 * w as i64 + dx as i64).max(1) as usize
                };
                if dist < len as usize {
                    st.overlapping_copies += 1;
                }
                let (s, eb, ev) = prefix(len);
                c[0].put(bw, 256 + s);
                bw.put(ev, eb);
                let (s, eb, ev) = prefix(code);
                c[4].put(bw, s);
                bw.put(ev, eb);
            }
        }
    }
}

// ----------------------------------------------------------------------------------------------------------
// transforms

/// The predictor modes of the blocks.
#[derive(Clone, Debug)]
pub enum Modes {
    /// Every block the same mode.
    All(u8),
    /// Block i uses `list[i % list.len()]` (values up to 15; 14 and 15 predict black, as libwebp does).
    Cycle(Vec<u8>),
}

/// One transform to apply (in the order given).
#[derive(Clone, Debug)]
pub enum T {
    Predictor {
        bits: u32,
        modes: Modes,
    },
    /// Multipliers of block i: `(i * 37 + k1, i * 91 + k2, i * 13 + k3)` as green-to-red, green-to-blue,
    /// red-to-blue.
    Color {
        bits: u32,
        k: (u8, u8, u8),
    },
    SubtractGreen,
    /// Colour indexing with the image's colours (at most 256), in order of first appearance.
    Palette,
}

/// Options for a whole stream.
#[derive(Clone, Debug)]
pub struct Opts {
    pub transforms: Vec<T>,
    pub main: Entropy,
    /// Options for the sub-images (transform data, colour table, meta image).
    pub sub: Entropy,
    pub groups: Option<Groups>,
    /// The alpha_is_used hint.
    pub alpha: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { transforms: Vec::new(), main: Entropy::default(), sub: Entropy::default(), groups: None, alpha: true }
    }
}

fn add(a: u32, b: u32) -> u32 {
    let mut v = 0;
    for i in 0..4 {
        v |= (((a >> (8 * i)) as u8).wrapping_add((b >> (8 * i)) as u8) as u32) << (8 * i);
    }
    v
}

fn sub(a: u32, b: u32) -> u32 {
    let mut v = 0;
    for i in 0..4 {
        v |= (((a >> (8 * i)) as u8).wrapping_sub((b >> (8 * i)) as u8) as u32) << (8 * i);
    }
    v
}

fn c(v: u32, i: u32) -> i32 {
    ((v >> (8 * i)) & 0xFF) as i32
}

fn avg(a: u32, b: u32) -> u32 {
    let mut v = 0;
    for i in 0..4 {
        v |= (((c(a, i) + c(b, i)) / 2) as u32) << (8 * i);
    }
    v
}

/// The prediction of mode `m` from the left, top, top-left and top-right pixels (written from the spec).
pub fn predict(m: u8, l: u32, t: u32, tl: u32, tr: u32) -> u32 {
    match m {
        0 | 14 | 15 => 0xFF00_0000,
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => avg(avg(l, tr), t),
        6 => avg(l, tl),
        7 => avg(l, t),
        8 => avg(tl, t),
        9 => avg(t, tr),
        10 => avg(avg(l, tl), avg(t, tr)),
        11 => {
            // estimate p = L + T - TL; pick L when p is closer to it
            let (mut pl, mut pt) = (0, 0);
            for i in 0..4 {
                let p = c(l, i) + c(t, i) - c(tl, i);
                pl += (p - c(l, i)).abs();
                pt += (p - c(t, i)).abs();
            }
            if pl < pt {
                l
            } else {
                t
            }
        }
        12 => {
            let mut v = 0;
            for i in 0..4 {
                v |= ((c(l, i) + c(t, i) - c(tl, i)).clamp(0, 255) as u32) << (8 * i);
            }
            v
        }
        13 => {
            let a = avg(l, t);
            let mut v = 0;
            for i in 0..4 {
                let (x, y) = (c(a, i), c(tl, i));
                v |= ((x + (x - y) / 2).clamp(0, 255) as u32) << (8 * i);
            }
            v
        }
        _ => unreachable!(),
    }
}

fn delta(t: u8, c: u8) -> i32 {
    ((t as i8 as i32) * (c as i8 as i32)) >> 5
}

/// The block data of a transform with `bits`-sized blocks over a `w` x `h` image.
fn blocks(w: usize, h: usize, bits: u32) -> (usize, usize) {
    (w.div_ceil(1 << bits), h.div_ceil(1 << bits))
}

/// Builds a VP8L stream (with its header) of `img` and what it used.
pub fn vp8l(img: &Img, o: &Opts) -> (Vec<u8>, Stats) {
    let mut st = Stats::default();
    let mut bw = BitW::default();
    bw.put(0x2F, 8);
    bw.put(img.w - 1, 14);
    bw.put(img.h - 1, 14);
    bw.put(o.alpha as u32, 1);
    bw.put(0, 3);
    let (w, h) = (img.w as usize, img.h as usize);
    let mut cur = img.px.clone();
    let mut cw = w;
    for t in &o.transforms {
        bw.put(1, 1);
        match t {
            T::Predictor { bits, modes } => {
                st.transforms.push(0);
                bw.put(0, 2);
                bw.put(bits - 2, 3);
                let (bw_, bh) = blocks(cw, h, *bits);
                let mode_of = |i: usize| match modes {
                    Modes::All(m) => *m,
                    Modes::Cycle(v) => v[i % v.len()],
                };
                let data: Vec<u32> = (0..bw_ * bh).map(|i| 0xFF00_0000 | ((mode_of(i) as u32) << 8)).collect();
                let mut res = cur.clone();
                for y in 0..h {
                    for x in 0..cw {
                        let i = y * cw + x;
                        let pred = if y == 0 && x == 0 {
                            0xFF00_0000
                        } else if y == 0 {
                            cur[i - 1]
                        } else if x == 0 {
                            cur[i - cw]
                        } else {
                            let m = mode_of((y >> bits) * bw_ + (x >> bits));
                            st.modes[m as usize] += 1;
                            let tr = cur[i - cw + 1]; // the rightmost pixel's top-right is the row's first pixel
                            predict(m, cur[i - 1], cur[i - cw], cur[i - cw - 1], tr)
                        };
                        res[i] = sub(cur[i], pred);
                    }
                }
                write_image(&mut bw, &data, bw_, &o.sub, None, &o.sub, &mut st);
                cur = res;
            }
            T::Color { bits, k } => {
                st.transforms.push(1);
                bw.put(1, 2);
                bw.put(bits - 2, 3);
                let (bw_, bh) = blocks(cw, h, *bits);
                let mult = |i: usize| {
                    let i = i as u32;
                    ((i * 37 + k.0 as u32) as u8, (i * 91 + k.1 as u32) as u8, (i * 13 + k.2 as u32) as u8)
                };
                let data: Vec<u32> = (0..bw_ * bh)
                    .map(|i| {
                        let (g2r, g2b, r2b) = mult(i);
                        0xFF00_0000 | (r2b as u32) << 16 | (g2b as u32) << 8 | g2r as u32
                    })
                    .collect();
                for y in 0..h {
                    for x in 0..cw {
                        let (g2r, g2b, r2b) = mult((y >> bits) * bw_ + (x >> bits));
                        let v = cur[y * cw + x];
                        let (r, g, b) = ((v >> 16) as u8, (v >> 8) as u8, v as u8);
                        let nr = (r as i32 - delta(g2r, g)) as u8;
                        let nb = (b as i32 - delta(g2b, g) - delta(r2b, r)) as u8;
                        cur[y * cw + x] = (v & 0xFF00_FF00) | (nr as u32) << 16 | nb as u32;
                    }
                }
                write_image(&mut bw, &data, bw_, &o.sub, None, &o.sub, &mut st);
            }
            T::SubtractGreen => {
                st.transforms.push(2);
                bw.put(2, 2);
                for v in cur.iter_mut() {
                    let g = (*v >> 8) as u8;
                    let r = ((*v >> 16) as u8).wrapping_sub(g);
                    let b = (*v as u8).wrapping_sub(g);
                    *v = (*v & 0xFF00_FF00) | (r as u32) << 16 | b as u32;
                }
            }
            T::Palette => {
                let mut table: Vec<u32> = Vec::new();
                for &v in &cur {
                    if !table.contains(&v) {
                        table.push(v);
                    }
                }
                assert!(table.len() <= 256, "{} colours", table.len());
                let idx: Vec<u8> = cur.iter().map(|v| table.iter().position(|t| t == v).unwrap() as u8).collect();
                let (packed, pw) = indexing(&mut bw, &table, &idx, cw, h, &o.sub, &mut st);
                cur = packed;
                cw = pw;
            }
        }
    }
    bw.put(0, 1);
    write_main(&mut bw, &cur, cw, o, &mut st);
    (bw.finish(), st)
}

fn write_main(bw: &mut BitW, px: &[u32], w: usize, o: &Opts, st: &mut Stats) {
    write_image(bw, px, w, &o.main, Some(o.groups.as_ref()), &o.sub, st);
}

/// Writes the colour-indexing transform (type bits, table size, table sub-image) for `idx` into `table`, and returns
/// the packed image.
fn indexing(
    bw: &mut BitW,
    table: &[u32],
    idx: &[u8],
    w: usize,
    h: usize,
    sub: &Entropy,
    st: &mut Stats,
) -> (Vec<u32>, usize) {
    st.transforms.push(3);
    bw.put(3, 2);
    bw.put(table.len() as u32 - 1, 8);
    let n = table.len();
    let wbits = if n <= 2 {
        3
    } else if n <= 4 {
        2
    } else if n <= 16 {
        1
    } else {
        0
    };
    st.wbits = Some(wbits);
    let deltas: Vec<u32> = (0..n).map(|i| if i == 0 { table[0] } else { sub_px(table[i], table[i - 1]) }).collect();
    write_image(bw, &deltas, n, sub, None, sub, st);
    let per = 1usize << wbits;
    let bpp = 8 >> wbits;
    let pw = w.div_ceil(per);
    let mut packed = vec![0u32; pw * h];
    for y in 0..h {
        for x in 0..w {
            let g = &mut packed[y * pw + x / per];
            *g |= (idx[y * w + x] as u32) << (8 + (x % per) as u32 * bpp);
        }
    }
    for p in packed.iter_mut() {
        *p |= 0xFF00_0000;
    }
    (packed, pw)
}

fn sub_px(a: u32, b: u32) -> u32 {
    sub(a, b)
}

/// Builds a stream whose first transform is colour indexing with the given table and indices (which may point
/// past the table), followed by `o.transforms` on the packed image.
pub fn vp8l_indexed(w: u32, h: u32, table: &[u32], idx: &[u8], o: &Opts) -> (Vec<u8>, Stats) {
    let mut st = Stats::default();
    let mut bw = BitW::default();
    bw.put(0x2F, 8);
    bw.put(w - 1, 14);
    bw.put(h - 1, 14);
    bw.put(o.alpha as u32, 1);
    bw.put(0, 3);
    bw.put(1, 1);
    let (packed, pw) = indexing(&mut bw, table, idx, w as usize, h as usize, &o.sub, &mut st);
    assert!(o.transforms.is_empty(), "only the table here");
    bw.put(0, 1);
    write_main(&mut bw, &packed, pw, o, &mut st);
    (bw.finish(), st)
}

// ----------------------------------------------------------------------------------------------------------
// containers

/// A RIFF/WEBP file of the given chunks (odd sizes padded).
pub fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    for (id, data) in chunks {
        body.extend_from_slice(*id);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut f = b"RIFF".to_vec();
    f.extend_from_slice(&(body.len() as u32).to_le_bytes());
    f.extend(body);
    f
}

/// A simple lossless file.
pub fn simple(stream: &[u8]) -> Vec<u8> {
    riff(&[(b"VP8L", stream)])
}

fn le24(v: u32) -> [u8; 3] {
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

pub const ICC: u8 = 0x20;
pub const ALPHA: u8 = 0x10;
pub const EXIF: u8 = 0x08;
pub const XMP: u8 = 0x04;
pub const ANIM: u8 = 0x02;

/// A VP8X chunk's payload.
pub fn vp8x(flags: u8, w: u32, h: u32) -> Vec<u8> {
    let mut v = vec![flags, 0, 0, 0];
    v.extend_from_slice(&le24(w - 1));
    v.extend_from_slice(&le24(h - 1));
    v
}

/// An ANMF chunk's payload: offset (even), size, duration, flags, then the frame's chunks.
pub fn anmf(x: u32, y: u32, w: u32, h: u32, frame: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&le24(x / 2));
    v.extend_from_slice(&le24(y / 2));
    v.extend_from_slice(&le24(w - 1));
    v.extend_from_slice(&le24(h - 1));
    v.extend_from_slice(&le24(100));
    v.push(0);
    let inner = riff(frame);
    v.extend_from_slice(&inner[12..]);
    v
}

/// An ANIM chunk's payload (background colour, loop count).
pub fn anim() -> Vec<u8> {
    vec![0, 0, 0, 0, 0, 0]
}
