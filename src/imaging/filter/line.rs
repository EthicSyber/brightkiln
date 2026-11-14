//! One-dimensional filter passes along rows or columns of working floats.

/// A one-dimensional pass: explicit taps, or a cascade of (extended) box filters.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    /// `out[i] = sum over k of taps[k] * in[i - anchor + k]`, summed with k rising (zero taps skipped).
    Taps { taps: Vec<f32>, anchor: usize },
    /// `n` passes of a box of radius `r` with end taps of relative weight `alpha` (0..1) one further out.
    Boxes { r: usize, alpha: f64, n: usize },
}

impl Line {
    /// The pass that changes nothing.
    pub(crate) fn identity() -> Line {
        Line::Taps { taps: vec![1.0], anchor: 0 }
    }

    pub(crate) fn is_identity(&self) -> bool {
        matches!(self, Line::Taps { taps, .. } if taps.len() == 1 && taps[0] == 1.0)
    }

    /// How far a pixel's result reaches before and after it.
    pub(crate) fn reach(&self) -> (usize, usize) {
        match self {
            Line::Taps { taps, anchor } => (*anchor, taps.len() - 1 - anchor),
            Line::Boxes { r, alpha, n } => {
                let e = n * (r + (*alpha > 0.0) as usize);
                (e, e)
            }
        }
    }

    /// Filters `rows` rows of `len` pixels of `nc` channels; each row comes out `len - before - after` long.
    pub(crate) fn rows(&self, src: Vec<f32>, rows: usize, len: usize, nc: usize) -> Vec<f32> {
        if self.is_identity() {
            return src;
        }
        match self {
            Line::Taps { taps, .. } => {
                let out_len = len + 1 - taps.len();
                let mut out = vec![0.0f32; rows * out_len * nc];
                for (o, s) in out.chunks_exact_mut(out_len * nc).zip(src.chunks_exact(len * nc)) {
                    for (k, &t) in taps.iter().enumerate() {
                        if t == 0.0 {
                            continue;
                        }
                        for (a, &b) in o.iter_mut().zip(&s[k * nc..(k + out_len) * nc]) {
                            *a += t * b;
                        }
                    }
                }
                out
            }
            Line::Boxes { r, alpha, n } => {
                let mut cur = src;
                let mut l = len;
                for _ in 0..*n {
                    let e = r + (*alpha > 0.0) as usize;
                    let ol = l - 2 * e;
                    let mut out = vec![0.0f32; rows * ol * nc];
                    for (o, s) in out.chunks_exact_mut(ol * nc).zip(cur.chunks_exact(l * nc)) {
                        let finite = s.iter().all(|v| v.is_finite());
                        for c in 0..nc {
                            box_strided(s, o, c, nc, ol, *r, *alpha, finite);
                        }
                    }
                    cur = out;
                    l = ol;
                }
                cur
            }
        }
    }

    /// Filters `rows` rows of `width` pixels of `nc` channels down the columns; `rows - before - after` rows come
    /// out.
    pub(crate) fn cols(&self, src: Vec<f32>, rows: usize, width: usize, nc: usize) -> Vec<f32> {
        if self.is_identity() {
            return src;
        }
        let m = width * nc;
        match self {
            Line::Taps { taps, .. } => {
                let out_rows = rows + 1 - taps.len();
                let mut out = vec![0.0f32; out_rows * m];
                for (i, o) in out.chunks_exact_mut(m).enumerate() {
                    for (k, &t) in taps.iter().enumerate() {
                        if t == 0.0 {
                            continue;
                        }
                        for (a, &b) in o.iter_mut().zip(&src[(i + k) * m..(i + k + 1) * m]) {
                            *a += t * b;
                        }
                    }
                }
                out
            }
            Line::Boxes { r, alpha, n } => {
                let mut cur = src;
                let mut rr = rows;
                for _ in 0..*n {
                    let e = r + (*alpha > 0.0) as usize;
                    let or = rr - 2 * e;
                    let mut out = vec![0.0f32; or * m];
                    box_cols(&cur, &mut out, m, or, *r, *alpha);
                    cur = out;
                    rr = or;
                }
                cur
            }
        }
    }
}

/// The weight of each inner tap of an extended box.
fn box_weight(r: usize, alpha: f64) -> f64 {
    1.0 / ((2 * r + 1) as f64 + 2.0 * alpha)
}

/// One extended box pass along channel `c` of a row (`out_len` results). Running sums in f64; rows holding
/// non-finite values are summed directly so they spread only as far as the box reaches.
#[allow(clippy::too_many_arguments)]
fn box_strided(s: &[f32], o: &mut [f32], c: usize, nc: usize, out_len: usize, r: usize, alpha: f64, finite: bool) {
    let x = |i: usize| s[i * nc + c] as f64;
    let wgt = box_weight(r, alpha);
    let e = r + (alpha > 0.0) as usize;
    let ends = |i: usize| if alpha > 0.0 { alpha * (x(i + e - r - 1) + x(i + e + r + 1)) } else { 0.0 };
    if !finite {
        for i in 0..out_len {
            let mut sum = 0.0;
            for j in i + e - r..=i + e + r {
                sum += x(j);
            }
            o[i * nc + c] = (wgt * (sum + ends(i))) as f32;
        }
        return;
    }
    let mut sum = 0.0;
    for j in e - r..=e + r {
        sum += x(j);
    }
    for i in 0..out_len {
        o[i * nc + c] = (wgt * (sum + ends(i))) as f32;
        if i + 1 < out_len {
            sum += x(i + e + r + 1) - x(i + e - r);
        }
    }
}

/// One extended box pass down the columns of rows `m` floats wide, giving `out_rows` rows.
fn box_cols(s: &[f32], o: &mut [f32], m: usize, out_rows: usize, r: usize, alpha: f64) {
    let row = |i: usize| &s[i * m..(i + 1) * m];
    let wgt = box_weight(r, alpha);
    let e = r + (alpha > 0.0) as usize;
    let finite = s.iter().all(|v| v.is_finite());
    let mut sum = vec![0.0f64; m];
    if finite {
        for j in e - r..=e + r {
            for (a, &b) in sum.iter_mut().zip(row(j)) {
                *a += b as f64;
            }
        }
    }
    for i in 0..out_rows {
        if !finite {
            sum.iter_mut().for_each(|v| *v = 0.0);
            for j in i + e - r..=i + e + r {
                for (a, &b) in sum.iter_mut().zip(row(j)) {
                    *a += b as f64;
                }
            }
        }
        let out = &mut o[i * m..(i + 1) * m];
        if alpha > 0.0 {
            let (lo, hi) = (row(i + e - r - 1), row(i + e + r + 1));
            for (k, v) in out.iter_mut().enumerate() {
                *v = (wgt * (sum[k] + alpha * (lo[k] as f64 + hi[k] as f64))) as f32;
            }
        } else {
            for (v, &a) in out.iter_mut().zip(&sum) {
                *v = (wgt * a) as f32;
            }
        }
        if finite && i + 1 < out_rows {
            let (add, sub) = (row(i + e + r + 1), row(i + e - r));
            for (k, a) in sum.iter_mut().enumerate() {
                *a += add[k] as f64 - sub[k] as f64;
            }
        }
    }
}
