//! Lossy (VP8) images on threads: a pipeline over macroblock rows. The calling thread reads the modes and tokens
//! of each row ([`vp8::Frame::read`]); one thread reconstructs the rows behind it ([`vp8::Recon::row`]) and one
//! loop-filters them, in order (the same thread when there are fewer than 4); the other threads convert bands of [`TILE`] rows to RGB as soon as every row they read is final, and the `ALPH`
//! plane decodes on a thread of its own. Each step computes what it computes on one thread, so the pixels,
//! errors and warnings are the same for every thread count. Small frames decode on one thread.

use super::riff::Chunk;
use super::vp8::{self, MbRow};
use super::yuv::{self, Layout};
use super::{alpha, damaged, DecodeOptions};
use crate::imaging::{ImagingError, Raster, Runner, TILE};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Condvar, Mutex, OnceLock};

/// Frames of fewer macroblocks than this decode on one thread: starting threads would cost more than they save.
const PIPELINE_MBS: usize = 1024;

/// Rows reconstructed ahead of the filter at most.
const AHEAD: usize = 4;

#[cfg(test)]
thread_local! {
    /// How many frames this thread decoded through the pipeline.
    pub(crate) static PIPELINED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Decodes the `VP8 ` chunk `c` and, with `alpha`, its `ALPH` chunk `alph` into RGBA (opaque without an `ALPH`
/// chunk), else into RGB.
pub(crate) fn decode(
    c: &Chunk,
    alph: Option<&Chunk>,
    alpha: bool,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<Raster, ImagingError> {
    let mut fr = vp8::Frame::open(c.data, c.data_at(), &opts.limits, opts.strict, warnings)?;
    let l = Layout {
        width: fr.width,
        height: fr.height,
        ys: fr.ys,
        uvs: fr.uvs,
        rgba: alpha,
        fancy: opts.fancy_upsampling,
    };
    let alph = alph.filter(|_| alpha);
    let runner = Runner::new(opts.threads);
    if runner.threads() < 2 || fr.mbw * fr.mbh < PIPELINE_MBS {
        return serial(&mut fr, (c, alph), &l, opts, &runner, warnings);
    }
    #[cfg(test)]
    PIPELINED.with(|n| n.set(n.get() + 1));
    pipelined(&mut fr, (c, alph), &l, opts, runner.threads(), warnings)
}

/// One row after another, then the conversion by bands on the runner (as before 4k4).
fn serial(
    fr: &mut vp8::Frame,
    (c, alph): (&Chunk, Option<&Chunk>),
    l: &Layout,
    opts: &DecodeOptions,
    runner: &Runner,
    warnings: &mut Vec<ImagingError>,
) -> Result<Raster, ImagingError> {
    let mut rows: Vec<MbRow> = Vec::with_capacity(fr.mbh);
    let mut damage = None;
    let mut t = fr.new_tokens()?;
    for mby in 0..fr.mbh {
        let mut r = fr.new_row()?;
        if let Err(e) = fr.row(mby, &mut t, &mut r) {
            damage = Some(e);
            break;
        }
        vp8::filter(fr.filter_type, (fr.ys, fr.uvs), rows.last_mut(), &mut r);
        rows.push(r);
    }
    damaged(damage, c, opts, warnings)?;
    let plane = match alph {
        Some(a) => {
            let mut ad = alpha::decode(a, l.width, l.height, &opts.limits, opts.strict, warnings)?;
            damaged(ad.damage.take(), a, opts, warnings)?;
            Some(ad.plane)
        }
        None => None,
    };
    let n = (rows.len() * 16).min(l.height as usize);
    let bands = runner.bands(l.height, TILE, |y0, bh| yuv::band(&rows[..], l, n, plane.as_deref(), (y0, bh)))?;
    yuv::assemble(l, bands)
}

/// What the stages have finished: rows filtered (final), whether the filter is done (no more rows will come),
/// whether the alpha plane is in [`Shared::alpha`] (or failed), and whether the decode will fail anyway (damage
/// that is an error: the bands are then not converted, as one thread does not convert them).
#[derive(Clone, Copy, Default)]
struct State {
    done: usize,
    ended: bool,
    alpha: bool,
    abandon: bool,
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
    /// The final rows, set once each, in order.
    rows: Vec<OnceLock<MbRow>>,
    /// The alpha plane (None when its decode failed: the error is returned anyway).
    alpha: OnceLock<Option<Vec<u8>>>,
}

impl Shared {
    fn update(&self, f: impl FnOnce(&mut State)) {
        let mut g = self.st.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g);
        self.cv.notify_all();
    }

    /// Waits until `need` rows are final (or no more will come) and, with `alpha`, the plane is there.
    fn wait(&self, need: usize, alpha: bool) -> State {
        let mut g = self.st.lock().unwrap_or_else(|e| e.into_inner());
        while !((g.ended || g.done >= need) && (g.alpha || !alpha)) {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        *g
    }
}

/// Marks a stage finished when it ends, even by a panic (so no thread waits for it for ever).
struct Finish<'a>(&'a Shared, fn(&mut State));

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.update(self.1);
    }
}

/// The alpha plane's decode: its damage (or error) and its warnings, the plane into `sh.alpha`.
fn alpha_job(
    a: &Chunk,
    l: &Layout,
    opts: &DecodeOptions,
    sh: &Shared,
) -> (Result<Option<ImagingError>, ImagingError>, Vec<ImagingError>) {
    let _f = Finish(sh, |s| s.alpha = true);
    let mut w = Vec::new();
    let r = match alpha::decode(a, l.width, l.height, &opts.limits, opts.strict, &mut w) {
        Ok(mut ad) => {
            let d = ad.damage.take();
            if damaged(d.clone(), a, opts, &mut Vec::new()).is_err() {
                sh.update(|s| s.abandon = true);
            }
            let _ = sh.alpha.set(Some(ad.plane));
            Ok(d)
        }
        Err(e) => {
            let _ = sh.alpha.set(None);
            Err(e)
        }
    };
    (r, w)
}

type Band = Result<Vec<Vec<u8>>, ImagingError>;

/// The filter stage: each row filtered with the one above, which is then final.
#[derive(Default)]
struct Filt {
    prev: Option<MbRow>,
    done: usize,
}

impl Filt {
    fn push(&mut self, sh: &Shared, ft: u8, strides: (usize, usize), mut cur: MbRow) {
        vp8::filter(ft, strides, self.prev.as_mut(), &mut cur);
        if let Some(p) = self.prev.replace(cur) {
            self.finalize(sh, p);
        }
    }

    fn finalize(&mut self, sh: &Shared, p: MbRow) {
        let _ = sh.rows[self.done].set(p);
        self.done += 1;
        let d = self.done;
        sh.update(|s| s.done = d);
    }

    fn finish(mut self, sh: &Shared) {
        if let Some(p) = self.prev.take() {
            self.finalize(sh, p);
        }
    }
}

/// The reconstruction stage: rows from `rx` into new row buffers given to `put`, their tokens' buffers back to the
/// reader; the first allocation that fails, with its row (the reader then stops: its sends fail).
fn recon_stage(
    rx: mpsc::Receiver<(usize, vp8::Tokens)>,
    back: mpsc::Sender<vp8::Tokens>,
    mut rec: vp8::Recon,
    (mbw, at): (usize, u64),
    sh: &Shared,
    mut put: impl FnMut(MbRow),
) -> Option<(usize, ImagingError)> {
    for (mby, mut t) in rx {
        let mut r = match MbRow::alloc(mbw, at) {
            Ok(r) => r,
            Err(e) => {
                sh.update(|s| s.abandon = true);
                return Some((mby, e));
            }
        };
        rec.row(mby, &mut t, &mut r);
        let _ = back.send(t);
        put(r);
    }
    None
}

fn pipelined(
    fr: &mut vp8::Frame,
    (c, alph): (&Chunk, Option<&Chunk>),
    l: &Layout,
    opts: &DecodeOptions,
    threads: usize,
    warnings: &mut Vec<ImagingError>,
) -> Result<Raster, ImagingError> {
    let (mbh, h) = (fr.mbh, l.height as usize);
    let nbands = l.height.div_ceil(TILE) as usize;
    let sh = Shared {
        st: Mutex::new(State::default()),
        cv: Condvar::new(),
        rows: (0..mbh).map(|_| OnceLock::new()).collect(),
        alpha: OnceLock::new(),
    };
    let results: Mutex<Vec<Option<Band>>> = Mutex::new((0..nbands).map(|_| None).collect());
    let next = AtomicUsize::new(0);
    let (ft, strides, sizes) = (fr.filter_type, (fr.ys, fr.uvs), (fr.mbw, c.data_at()));
    // the threads: this one reads, one reconstructs, one filters when there are threads to spare (else the
    // reconstruction's thread filters too), then the alpha plane, then the conversion (this thread converts too
    // once it has read every row)
    let mut left = threads.saturating_sub(2);
    let filter_thread = left >= 2;
    left -= filter_thread as usize;
    let alpha_thread = alph.is_some() && left >= 1;
    left -= alpha_thread as usize;
    let converters = left;
    // a band: wait for its rows (and the plane), convert, keep the tiles in band order
    let convert = || loop {
        let b = next.fetch_add(1, Ordering::Relaxed);
        if b >= nbands {
            break;
        }
        let y0 = b as u32 * TILE;
        let bh = TILE.min(l.height - y0);
        // row y needs chroma row (y + 1) / 2, and knowing whether row y + 1 exists
        let last = (y0 + bh) as usize;
        let need = (last + 1).div_ceil(16).min(mbh);
        let st = sh.wait(need, alph.is_some());
        let plane = match (alph.is_some(), sh.alpha.get()) {
            _ if st.abandon => {
                results.lock().unwrap_or_else(|e| e.into_inner())[b] = Some(Ok(Vec::new()));
                continue;
            }
            (false, _) => None,
            (true, Some(Some(p))) => Some(&p[..]),
            // the plane failed: the error is returned, the band is never used
            _ => {
                results.lock().unwrap_or_else(|e| e.into_inner())[b] = Some(Ok(Vec::new()));
                continue;
            }
        };
        let rows = (st.done * 16).min(h);
        let r = yuv::band(&sh.rows[..], l, rows, plane, (y0, bh));
        results.lock().unwrap_or_else(|e| e.into_inner())[b] = Some(r);
    };
    let (read_err, recon_err, damage, alpha_out) = std::thread::scope(|s| {
        let sh = &sh;
        let (tx, rx) = mpsc::sync_channel::<(usize, vp8::Tokens)>(AHEAD);
        let (back, spare) = mpsc::channel::<vp8::Tokens>();
        let rec = fr.recon();
        let recon = if filter_thread {
            let (ftx, frx) = mpsc::sync_channel::<MbRow>(AHEAD);
            s.spawn(move || {
                let _f = Finish(sh, |s| s.ended = true);
                let mut f = Filt::default();
                for r in frx {
                    f.push(sh, ft, strides, r);
                }
                f.finish(sh);
            });
            s.spawn(move || {
                recon_stage(rx, back, rec, sizes, sh, |r| {
                    let _ = ftx.send(r);
                })
            })
        } else {
            s.spawn(move || {
                let _f = Finish(sh, |s| s.ended = true);
                let mut f = Filt::default();
                let e = recon_stage(rx, back, rec, sizes, sh, |r| f.push(sh, ft, strides, r));
                f.finish(sh);
                e
            })
        };
        let alpha_handle = match alph {
            Some(a) if alpha_thread => Some(s.spawn(move || alpha_job(a, l, opts, sh))),
            _ => None,
        };
        for _ in 0..converters {
            s.spawn(convert);
        }
        // modes and tokens here
        let (mut read_err, mut damage) = (None, None);
        for mby in 0..mbh {
            let mut t = match spare.try_recv() {
                Ok(t) => t,
                Err(_) => match fr.new_tokens() {
                    Ok(t) => t,
                    Err(e) => {
                        read_err = Some((mby, e));
                        break;
                    }
                },
            };
            if let Err(e) = fr.read(mby, &mut t) {
                damage = Some((mby, e));
                break;
            }
            if tx.send((mby, t)).is_err() {
                break;
            }
        }
        // known before the filter ends, so no band starts for a decode that fails
        let d = damage.as_ref().map(|(_, e): &(usize, ImagingError)| e.clone());
        if read_err.is_some() || damaged(d, c, opts, &mut Vec::new()).is_err() {
            sh.update(|s| s.abandon = true);
        }
        drop(tx);
        let alpha_out = match (alph, alpha_handle) {
            (_, Some(t)) => Some(t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))),
            (Some(a), None) => Some(alpha_job(a, l, opts, sh)),
            (None, None) => None,
        };
        convert();
        let recon_err = recon.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
        (read_err, recon_err, damage, alpha_out)
    });
    // the errors in the order one thread meets them: a row's allocation, then that row's damage
    let alloc = [read_err, recon_err].into_iter().flatten().min_by_key(|(k, _)| *k);
    if let Some((k, e)) = alloc {
        if damage.as_ref().is_none_or(|(d, _)| k <= *d) {
            return Err(e);
        }
    }
    damaged(damage.map(|(_, e)| e), c, opts, warnings)?;
    if let (Some(a), Some((r, w))) = (alph, alpha_out) {
        warnings.extend(w);
        damaged(r?, a, opts, warnings)?;
    }
    let mut bands = Vec::with_capacity(nbands);
    for b in results.into_inner().unwrap_or_else(|e| e.into_inner()) {
        bands.push(b.expect("every band converted")?);
    }
    yuv::assemble(l, bands)
}

#[cfg(test)]
mod tests {
    use super::super::{decode, encode, DecodeOptions, EncodeOptions, LossyOptions};
    use super::PIPELINED;
    use crate::imaging::{ImageMeta, PixelFormat, Raster};

    /// A picture with edges, gradients and noise, clear in places when `alpha`.
    fn picture(w: u32, h: u32, alpha: bool) -> Raster {
        let mut s = 0x1234_5678u32;
        let mut b = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let n = s >> 28;
                let edge = if (x / 37 + y / 23).is_multiple_of(3) { 60 } else { 0 };
                let a = if alpha { ((x * 7 + y * 3) % 300).min(255) as u8 } else { 255 };
                b.extend_from_slice(&[
                    ((x * 255 / w + edge + n) % 256) as u8,
                    ((y * 255 / h + n) % 256) as u8,
                    ((x ^ y) % 256) as u8,
                    a,
                ]);
            }
        }
        Raster::from_bytes(w, h, PixelFormat::RGBA8, &b).unwrap()
    }

    fn file(r: &Raster, q: f32, partitions: u8, strong: bool) -> Vec<u8> {
        let l = LossyOptions { quality: q, partitions, strong_filter: strong, ..Default::default() };
        encode(r, &ImageMeta::default(), &EncodeOptions { lossy: Some(l), threads: 1, ..Default::default() }).unwrap()
    }

    /// Everything a decode gives: pixels and warnings, or the error.
    fn outcome(f: &[u8], o: &DecodeOptions) -> String {
        match decode(f, o) {
            Ok(d) => format!("{:?} {:?} {:?}", d.raster.format(), d.raster.to_bytes(), d.warnings),
            Err(e) => format!("error {e:?}"),
        }
    }

    /// The pipeline gives what one thread gives, whole or cut short, with and without alpha, on any thread count.
    #[test]
    fn the_pipeline_gives_the_same_pixels_errors_and_warnings() {
        // 41 x 31 macroblocks (over the pipeline's 1024), the last ones partial; two bands of tiles
        let (w, h) = (650, 490);
        for (alpha, q, parts, strong) in [(false, 75.0, 0, true), (true, 40.0, 2, false), (true, 95.0, 1, true)] {
            let f = file(&picture(w, h, alpha), q, parts, strong);
            let mut cuts = vec![f.len()];
            cuts.extend([2, 5, 8, 9].map(|k| f.len() * k / 10));
            // damage inside the alpha plane's data (the VP8 frame whole)
            let mut bad = f.clone();
            if let Some(at) = f.windows(4).position(|w| w == b"ALPH") {
                let n = u32::from_le_bytes(f[at + 4..at + 8].try_into().unwrap()) as usize;
                for b in &mut bad[at + 9 + n / 2..at + 9 + n / 2 + 40] {
                    *b ^= 0x5A;
                }
            }
            for (cut, f) in cuts.into_iter().map(|c| (c, &f)).chain([(bad.len(), &bad)]) {
                for (partial, fancy) in [(false, true), (true, true), (true, false)] {
                    let o = |threads| DecodeOptions {
                        threads,
                        allow_partial: partial,
                        fancy_upsampling: fancy,
                        ..Default::default()
                    };
                    let want = outcome(&f[..cut], &o(1));
                    for threads in [2, 3, 4, 8] {
                        let before = PIPELINED.with(|n| n.get());
                        let got = outcome(&f[..cut], &o(threads));
                        assert_eq!(got, want, "alpha {alpha}, q {q}, cut {cut}, threads {threads}");
                        // (a cut file may end before the frame's headers)
                        if cut == f.len() {
                            assert_eq!(PIPELINED.with(|n| n.get()), before + 1, "pipeline taken");
                        }
                    }
                }
            }
        }
    }

    /// Frames under the pipeline's size decode on one thread whatever the thread count.
    #[test]
    fn small_frames_decode_on_one_thread() {
        let f = file(&picture(200, 150, true), 75.0, 0, true);
        let before = PIPELINED.with(|n| n.get());
        let a = decode(&f, &DecodeOptions { threads: 8, ..Default::default() }).unwrap();
        assert_eq!(PIPELINED.with(|n| n.get()), before);
        assert_eq!(a.raster, decode(&f, &DecodeOptions { threads: 1, ..Default::default() }).unwrap().raster);
    }
}
