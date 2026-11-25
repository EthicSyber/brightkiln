//! Writing the `ALPH` chunk of a lossy file: the levels optionally reduced (alpha quality under 100, the
//! pre-processing bit), filtered (none, horizontal, vertical or gradient, the inverse of [`alpha`](super::alpha)'s
//! unfilters) and stored raw or as a headerless VP8L stream holding the levels in its green channel.

use super::encode::Force;
use super::vp8l_enc::{self, Pixels, Settings};
use crate::imaging::{ImagingError, Runner};

/// How the alpha plane is written (checked by the caller).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AlphaParams {
    /// 0 to 100; under 100 reduces the number of levels.
    pub(crate) quality: u8,
    /// 0 none, 1 fast (estimated), 2 best (all tried).
    pub(crate) filter: u8,
    /// 0 raw, 1 compressed with the lossless encoder.
    pub(crate) method: u8,
    /// The lossy effort (0 to 6): it sets the lossless encoder's effort for the levels, how many filters
    /// "fast" tries and (from 5) a second set of transforms.
    pub(crate) effort: u8,
}

/// The lossless encoder's effort for the levels at each lossy effort.
const LOSSLESS_EFFORT: [u8; 7] = [0, 1, 1, 1, 1, 3, 5];

/// libwebp's gradient predictor.
fn gradient(a: u8, b: u8, c: u8) -> u8 {
    (a as i32 + b as i32 - c as i32).clamp(0, 255) as u8
}

/// Filters the plane: each level minus its prediction (wrapping), as the decoder's unfilters undo it.
fn filter(p: &[u8], w: usize, f: u8) -> Vec<u8> {
    if f == 0 {
        return p.to_vec();
    }
    let mut out = vec![0u8; p.len()];
    let h = p.len() / w.max(1);
    for y in 0..h {
        let cur = &p[y * w..y * w + w];
        let o = &mut out[y * w..y * w + w];
        if y == 0 {
            let mut pred = 0u8;
            for (d, &v) in o.iter_mut().zip(cur) {
                *d = v.wrapping_sub(pred);
                pred = v;
            }
            continue;
        }
        let prev = &p[(y - 1) * w..y * w];
        match f {
            1 => {
                let mut pred = prev[0];
                for (d, &v) in o.iter_mut().zip(cur) {
                    *d = v.wrapping_sub(pred);
                    pred = v;
                }
            }
            2 => {
                for ((d, &v), &t) in o.iter_mut().zip(cur).zip(prev) {
                    *d = v.wrapping_sub(t);
                }
            }
            _ => {
                let (mut left, mut top_left) = (prev[0], prev[0]);
                for ((d, &v), &top) in o.iter_mut().zip(cur).zip(prev) {
                    *d = v.wrapping_sub(gradient(left, top, top_left));
                    left = v;
                    top_left = top;
                }
            }
        }
    }
    out
}

/// The filters worth trying for "fast": none for few levels, otherwise the one whose residuals (sampled, in
/// steps of 16) spread least, and none too when there are many levels or the effort is high.
fn fast_filters(p: &[u8], w: usize, effort: u8) -> Vec<u8> {
    let mut seen = [false; 256];
    for &v in p {
        seen[v as usize] = true;
    }
    let colors = seen.iter().filter(|&&s| s).count();
    if colors <= 16 {
        return vec![0];
    }
    let h = p.len() / w;
    let mut bins = [[false; 16]; 4];
    let sd = |a: u8, b: u8| ((a as i32 - b as i32).unsigned_abs() >> 4) as usize;
    for y in (2..h.saturating_sub(1)).step_by(2) {
        let row = &p[y * w..];
        let up = &p[(y - 1) * w..];
        let mut mean = row[0] as u32;
        for x in (2..w.saturating_sub(1)).step_by(2) {
            let v = row[x];
            bins[0][sd(v, mean as u8)] = true;
            bins[1][sd(v, row[x - 1])] = true;
            bins[2][sd(v, up[x])] = true;
            bins[3][sd(v, gradient(row[x - 1], up[x], up[x - 1]))] = true;
            mean = (3 * mean + v as u32 + 2) >> 2;
        }
    }
    let score = |f: usize| bins[f].iter().enumerate().filter(|(_, &b)| b).map(|(i, _)| i).sum::<usize>();
    let best = (0..4).min_by_key(|&f| (score(f), f)).unwrap_or(0) as u8;
    let mut v = vec![best];
    if best != 0 && (effort > 3 || colors > 192) {
        v.insert(0, 0);
    }
    v
}

/// Reduces the levels to at most `n` by k-means over their histogram (integer centroids, a few rounds), as
/// libwebp's level quantization does.
fn reduce_levels(p: &mut [u8], n: usize) {
    let mut hist = [0u64; 256];
    for &v in p.iter() {
        hist[v as usize] += 1;
    }
    let used: Vec<usize> = (0..256).filter(|&v| hist[v] > 0).collect();
    if used.len() <= n || n < 2 {
        return;
    }
    let (lo, hi) = (used[0] as i64, used[used.len() - 1] as i64);
    // centroids in 1/256 steps
    let mut c: Vec<i64> = (0..n).map(|i| (lo * 256) + (hi - lo) * 256 * i as i64 / (n as i64 - 1)).collect();
    let mut map = [0usize; 256];
    for _ in 0..8 {
        let mut k = 0;
        for &v in &used {
            let x = v as i64 * 256;
            while k + 1 < n && (c[k + 1] - x).abs() < (c[k] - x).abs() {
                k += 1;
            }
            map[v] = k;
        }
        let mut sum = vec![0i64; n];
        let mut cnt = vec![0i64; n];
        for &v in &used {
            sum[map[v]] += v as i64 * 256 * hist[v] as i64;
            cnt[map[v]] += hist[v] as i64;
        }
        let mut moved = false;
        for i in 0..n {
            if cnt[i] > 0 {
                let m = (sum[i] + cnt[i] / 2) / cnt[i];
                moved |= m != c[i];
                c[i] = m;
            }
        }
        // keep the centroids in order so the nearest search above stays valid
        c.sort_unstable();
        if !moved {
            break;
        }
    }
    let mut k = 0;
    let mut table = [0u8; 256];
    for &v in &used {
        let x = v as i64 * 256;
        while k + 1 < n && (c[k + 1] - x).abs() < (c[k] - x).abs() {
            k += 1;
        }
        table[v] = ((c[k] + 128) >> 8).clamp(0, 255) as u8;
    }
    for v in p.iter_mut() {
        *v = table[*v as usize];
    }
}

/// The `ALPH` chunk's data for a `w` x `h` plane.
pub(crate) fn encode(plane: &[u8], w: u32, h: u32, p: &AlphaParams, runner: &Runner) -> Result<Vec<u8>, ImagingError> {
    let wu = w as usize;
    let mut levels = plane.to_vec();
    let mut pre = 0u8;
    if p.quality < 100 {
        let q = p.quality as usize;
        let n = if q <= 70 { 2 + q / 5 } else { 16 + (q - 70) * 8 };
        if n < 256 {
            reduce_levels(&mut levels, n);
            pre = 1;
        }
    }
    let filters: Vec<u8> = if p.method == 0 {
        vec![0]
    } else {
        match p.filter {
            0 => vec![0],
            1 => fast_filters(&levels, wu, p.effort),
            _ => vec![0, 1, 2, 3],
        }
    };
    // the lossless encoder's own choice of transforms; from effort 5 also the palette without the predictor (which
    // its estimate undervalues for planes of few levels), the smaller kept
    let variants: &[bool] = if p.method == 1 && p.effort >= 5 { &[false, true] } else { &[false] };
    let tries: Vec<(u8, bool)> = filters.iter().flat_map(|&f| variants.iter().map(move |&v| (f, v))).collect();
    let one = |(f, palette): (u8, bool), runner: &Runner| -> Result<Vec<u8>, ImagingError> {
        let data = filter(&levels, wu, f);
        let mut out = vec![p.method | (f << 2) | (pre << 4)];
        if p.method == 0 {
            out.extend_from_slice(&data);
        } else {
            let px: Vec<u32> = data.iter().map(|&v| 0xFF00_0000 | (v as u32) << 8).collect();
            let force = if palette {
                Force { palette: Some(true), predictor: Some(false), ..Force::default() }
            } else {
                Force::default()
            };
            let s = Settings {
                effort: LOSSLESS_EFFORT[p.effort.min(6) as usize],
                exact: true,
                reduce: true,
                alpha: false,
                force,
            };
            let (stream, _) = vp8l_enc::stream(w, h, Pixels::Argb(&px), &s, runner)?;
            out.extend_from_slice(&stream[5..]);
        }
        Ok(out)
    };
    let tries = if tries.len() > 1 {
        // the tries at once, the runner's threads shared among them
        let each = runner.with_threads(runner.threads() / tries.len());
        runner.items(tries.len(), |k| one(tries[k], &each))?
    } else {
        vec![one(tries[0], runner)?]
    };
    let mut best: Option<Vec<u8>> = None;
    for t in tries {
        if best.as_ref().is_none_or(|b| t.len() < b.len()) {
            best = Some(t);
        }
    }
    Ok(best.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every filter and effort gives the one-thread data on several threads (the tries share them).
    #[test]
    fn the_alpha_data_is_the_same_on_any_thread_count() {
        let (w, h) = (520u32, 330u32);
        let plane: Vec<u8> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                let d = ((x - 260).pow(2) + (y - 165).pow(2)) as f64;
                ((150.0 - d.sqrt()) * 3.0).clamp(0.0, 255.0) as u8 ^ ((i % 7 == 0) as u8)
            })
            .collect();
        for (quality, filter, effort) in [(100, 1, 4), (100, 2, 6), (50, 1, 5), (100, 0, 1)] {
            let p = AlphaParams { quality, filter, method: 1, effort };
            let one = encode(&plane, w, h, &p, &Runner::new(1)).unwrap();
            for threads in [2, 3, 8] {
                assert_eq!(
                    encode(&plane, w, h, &p, &Runner::new(threads)).unwrap(),
                    one,
                    "{quality} {filter} {effort}"
                );
            }
        }
    }
}
