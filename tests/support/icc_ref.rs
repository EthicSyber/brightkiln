//! ICC profiles for tests (a writer of any tags, version 2 or 4) and an independent reference of brightkiln's
//! colour transform rule (`imaging::color::Transform`'s documentation), written again from the ICC specification:
//! its own tag reading, curves and matrices, giving the codes the rule gives.
#![allow(dead_code)]

// ---- writing profiles ----------------------------------------------------------------------------------------

pub fn s15(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

pub fn xyz(v: [f64; 3]) -> Vec<u8> {
    let mut o = b"XYZ \0\0\0\0".to_vec();
    for c in v {
        o.extend_from_slice(&s15(c));
    }
    o
}

pub fn curv(samples: &[u16]) -> Vec<u8> {
    let mut o = b"curv\0\0\0\0".to_vec();
    o.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    for s in samples {
        o.extend_from_slice(&s.to_be_bytes());
    }
    o
}

pub fn para(kind: u16, params: &[f64]) -> Vec<u8> {
    let mut o = b"para\0\0\0\0".to_vec();
    o.extend_from_slice(&kind.to_be_bytes());
    o.extend_from_slice(&[0, 0]);
    for p in params {
        o.extend_from_slice(&s15(*p));
    }
    o
}

pub fn desc_v2(s: &str) -> Vec<u8> {
    let mut o = b"desc\0\0\0\0".to_vec();
    o.extend_from_slice(&(s.len() as u32 + 1).to_be_bytes());
    o.extend_from_slice(s.as_bytes());
    o.push(0);
    o.extend_from_slice(&[0; 12]); // empty Unicode and ScriptCode parts
    o.extend_from_slice(&[0; 67]);
    o
}

/// A profile of any header and tags (each tag's data written in order, 4-aligned).
pub struct IccFix {
    pub version: [u8; 2],
    pub class: [u8; 4],
    pub space: [u8; 4],
    pub pcs: [u8; 4],
    pub tags: Vec<([u8; 4], Vec<u8>)>,
}

impl IccFix {
    pub fn new(version: u8) -> IccFix {
        IccFix { version: [version, 0x10], class: *b"mntr", space: *b"RGB ", pcs: *b"XYZ ", tags: Vec::new() }
    }

    /// An RGB matrix/TRC profile: the colorants (columns of `m`) and three curve tags.
    pub fn rgb(version: u8, m: [[f64; 3]; 3], curves: [Vec<u8>; 3], name: &str) -> IccFix {
        let mut f = IccFix::new(version);
        f.tags.push((*b"desc", desc_v2(name)));
        f.tags.push((*b"wtpt", xyz([0.9642, 1.0, 0.8249])));
        for (i, n) in [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().enumerate() {
            f.tags.push((*n, xyz([m[0][i], m[1][i], m[2][i]])));
        }
        for (c, n) in curves.into_iter().zip([b"rTRC", b"gTRC", b"bTRC"]) {
            f.tags.push((*n, c));
        }
        f
    }

    pub fn grey(version: u8, curve: Vec<u8>) -> IccFix {
        let mut f = IccFix::new(version);
        f.space = *b"GRAY";
        f.tags.push((*b"kTRC", curve));
        f
    }

    pub fn bytes(&self) -> Vec<u8> {
        let base = 132 + 12 * self.tags.len();
        let (mut table, mut data) = (Vec::new(), Vec::new());
        for (n, t) in &self.tags {
            table.extend_from_slice(n);
            table.extend_from_slice(&((base + data.len()) as u32).to_be_bytes());
            table.extend_from_slice(&(t.len() as u32).to_be_bytes());
            data.extend_from_slice(t);
            while !data.len().is_multiple_of(4) {
                data.push(0);
            }
        }
        let mut o = vec![0u8; 128];
        o[0..4].copy_from_slice(&((base + data.len()) as u32).to_be_bytes());
        o[8..10].copy_from_slice(&self.version);
        o[12..16].copy_from_slice(&self.class);
        o[16..20].copy_from_slice(&self.space);
        o[20..24].copy_from_slice(&self.pcs);
        o[36..40].copy_from_slice(b"acsp");
        o[68..72].copy_from_slice(&s15(0.9642));
        o[72..76].copy_from_slice(&s15(1.0));
        o[76..80].copy_from_slice(&s15(0.8249));
        o.extend_from_slice(&(self.tags.len() as u32).to_be_bytes());
        o.extend_from_slice(&table);
        o.extend_from_slice(&data);
        o
    }
}

// ---- the reference ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum RCurve {
    Id,
    Pow(f64),
    Samples(Vec<u16>),
    Para(u16, [f64; 7]),
}

impl RCurve {
    pub fn at(&self, x: f64) -> f64 {
        let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
        let pw = |t: f64, g: f64| if t > 0.0 { t.powf(g) } else { 0.0 };
        let y = match self {
            RCurve::Id => x,
            RCurve::Pow(g) => x.powf(*g),
            RCurve::Samples(s) if s.len() == 1 => s[0] as f64 / 65535.0,
            RCurve::Samples(s) => {
                let last = s.len() - 1;
                let pos = x * last as f64;
                let mut i = pos.floor() as usize;
                if i > last - 1 {
                    i = last - 1;
                }
                let f = pos - i as f64;
                (s[i] as f64 + (s[i + 1] as f64 - s[i] as f64) * f) / 65535.0
            }
            RCurve::Para(k, p) => {
                let (g, a, b, c, d, e, f) = (p[0], p[1], p[2], p[3], p[4], p[5], p[6]);
                match k {
                    1 => pw(a * x + b, g),
                    2 => pw(a * x + b, g) + c,
                    3 if x >= d => pw(a * x + b, g),
                    3 => c * x,
                    _ if x >= d => pw(a * x + b, g) + e,
                    _ => c * x + f,
                }
            }
        };
        if y.is_nan() {
            0.0
        } else {
            unit(y)
        }
    }
}

fn unit(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

#[derive(Clone, Debug)]
pub struct RProfile {
    pub grey: bool,
    /// Rows X, Y, Z.
    pub m: [[f64; 3]; 3],
    pub curves: Vec<RCurve>,
}

fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn find<'a>(b: &'a [u8], name: &[u8]) -> &'a [u8] {
    let n = u32at(b, 128) as usize;
    for i in 0..n {
        let e = 132 + 12 * i;
        if &b[e..e + 4] == name {
            let (o, l) = (u32at(b, e + 4) as usize, u32at(b, e + 8) as usize);
            return &b[o..o + l];
        }
    }
    panic!("no {:?}", std::str::from_utf8(name))
}

fn rcurve(t: &[u8]) -> RCurve {
    if &t[0..4] == b"curv" {
        let n = u32at(t, 8) as usize;
        let s: Vec<u16> = (0..n).map(|i| u16::from_be_bytes([t[12 + 2 * i], t[13 + 2 * i]])).collect();
        match n {
            0 => RCurve::Id,
            1 => RCurve::Pow(s[0] as f64 / 256.0),
            _ => RCurve::Samples(s),
        }
    } else {
        let k = u16::from_be_bytes([t[8], t[9]]);
        let np = [1, 3, 4, 5, 7][k as usize];
        let mut p = [0.0; 7];
        for (i, v) in p.iter_mut().enumerate().take(np) {
            *v = u32at(t, 12 + 4 * i) as i32 as f64 / 65536.0;
        }
        if k == 0 {
            RCurve::Pow(p[0])
        } else {
            RCurve::Para(k, p)
        }
    }
}

/// A supported profile read again (panics on anything else: the tests give only good ones).
pub fn read(b: &[u8]) -> RProfile {
    if &b[16..20] == b"GRAY" {
        return RProfile { grey: true, m: [[0.0; 3]; 3], curves: vec![rcurve(find(b, b"kTRC"))] };
    }
    let mut m = [[0.0; 3]; 3];
    for (j, n) in [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().enumerate() {
        let t = find(b, n);
        for (i, row) in m.iter_mut().enumerate() {
            row[j] = u32at(t, 8 + 4 * i) as i32 as f64 / 65536.0;
        }
    }
    let curves = [b"rTRC", b"gTRC", b"bTRC"].into_iter().map(|n| rcurve(find(b, n))).collect();
    RProfile { grey: false, m, curves }
}

fn inv(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let (a, b, c) = (m[0][0], m[0][1], m[0][2]);
    let (d, e, f) = (m[1][0], m[1][1], m[1][2]);
    let (g, h, i) = (m[2][0], m[2][1], m[2][2]);
    let (ca, cb, cc) = (e * i - f * h, f * g - d * i, d * h - e * g);
    let det = a * ca + b * cb + c * cc;
    [
        [ca / det, (c * h - b * i) / det, (b * f - c * e) / det],
        [cb / det, (a * i - c * g) / det, (c * d - a * f) / det],
        [cc / det, (b * g - a * h) / det, (a * e - b * d) / det],
    ]
}

pub const D50: [f64; 3] = [63190.0 / 65536.0, 1.0, 54061.0 / 65536.0];

/// The transform's arithmetic for one profile pair at one code range (`max` 255 or 65535).
pub struct RTransform {
    pub src: RProfile,
    pub dst: RProfile,
    pub max: u32,
    t: [[f64; 3]; 3],
    v: [f64; 3],
    /// The destination's thresholds per curve.
    thr: Vec<Vec<f64>>,
}

impl RTransform {
    pub fn new(src: RProfile, dst: RProfile, max: u32) -> RTransform {
        let (mut t, mut v) = ([[0.0; 3]; 3], [0.0; 3]);
        if !dst.grey {
            let di = inv(&dst.m);
            for ((ti, vi), d) in t.iter_mut().zip(v.iter_mut()).zip(&di) {
                for (j, tij) in ti.iter_mut().enumerate() {
                    *tij = d[0] * src.m[0][j] + d[1] * src.m[1][j] + d[2] * src.m[2][j];
                }
                *vi = d[0] * D50[0] + d[1] * D50[1] + d[2] * D50[2];
            }
        }
        let thr = dst
            .curves
            .iter()
            .map(|c| {
                let mut out = Vec::with_capacity(max as usize);
                let mut top = f64::NEG_INFINITY;
                for k in 1..=max {
                    let y = c.at((k as f64 - 0.5) / max as f64);
                    if y > top {
                        top = y;
                    }
                    out.push(top);
                }
                out
            })
            .collect();
        RTransform { src, dst, max, t, v, thr }
    }

    /// The code for linear value `l` by curve `c` of the destination: thresholds at or below it, counted by
    /// bisection of the rising thresholds.
    pub fn code(&self, c: usize, l: f64) -> u32 {
        let t = &self.thr[c.min(self.thr.len() - 1)];
        let (mut lo, mut hi) = (0usize, t.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if t[mid] <= l {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo as u32
    }

    /// Linear values of the source to linear values of the destination (`x` 1 or 3 values).
    pub fn map(&self, x: &[f64]) -> Vec<f64> {
        match (self.src.grey, self.dst.grey) {
            (false, false) => (0..3).map(|i| self.t[i][0] * x[0] + self.t[i][1] * x[1] + self.t[i][2] * x[2]).collect(),
            (true, false) => (0..3).map(|i| self.v[i] * x[0]).collect(),
            (false, true) => vec![self.src.m[1][0] * x[0] + self.src.m[1][1] * x[1] + self.src.m[1][2] * x[2]],
            (true, true) => vec![x[0]],
        }
    }

    /// One pixel's colour codes (1 or 3; a grey pixel with an RGB source decoded by every curve) to the output's.
    pub fn codes(&self, px: &[u32], linear: bool) -> Vec<u32> {
        let m = self.max as f64;
        let dec = |c: usize, v: u32| if linear { v as f64 / m } else { self.src.curves[c].at(v as f64 / m) };
        let x: Vec<f64> = if self.src.grey {
            vec![dec(0, px[0])]
        } else if px.len() == 1 {
            (0..3).map(|c| dec(c, px[0])).collect()
        } else {
            (0..3).map(|c| dec(c, px[c])).collect()
        };
        let y = self.map(&x);
        y.iter()
            .enumerate()
            .map(|(c, &l)| {
                if linear {
                    if l.is_nan() {
                        0
                    } else {
                        (unit(l) * m).round() as u32
                    }
                } else {
                    self.code(c, l)
                }
            })
            .collect()
    }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n
    }
}
