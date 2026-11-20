//! Batch runs on several threads (`imaging::batch`, 4g2b): the same files, bytes, report and call order whatever
//! the thread count, `in_flight`, the memory budget or the order items finish in; admission under the budget;
//! progress; panics as failures; nothing partial left behind on failure or cancelling.

use brightkiln::imaging::batch::{
    Batch, CustomStep, Existing, FolderInput, Input, ItemOutput, ItemResult, ItemStatus, Output, OutputFolder,
    OutputFormat, Pipeline, Report, RunOptions, Size, Step, Template,
};
use brightkiln::imaging::filter::Sharpen;
use brightkiln::imaging::{
    self, AnimFrame, AnimatedRaster, Delay, EncodeOptions, ErrorKind, Format, ImageMeta, ImagingError, PixelFormat,
    Raster,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A temporary folder, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_par_{tag}_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }

    fn join(&self, s: &str) -> PathBuf {
        self.0.join(s)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file under `dir` (hidden temporary files included), relative with `/`, sorted.
fn listing(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut v = Vec::new();
    if dir.exists() {
        walk(dir, dir, &mut v);
    }
    v.sort();
    v
}

fn image(w: u32, h: u32, seed: u32) -> Raster {
    let mut img = Raster::new(w, h, PixelFormat::RGB8).unwrap();
    for y in 0..h {
        for x in 0..w {
            let n = ((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ seed) >> 24) as f32 / 255.0;
            img.set_pixel(x, y, [x as f32 / w as f32, n, y as f32 / h as f32, 1.0]);
        }
    }
    img
}

fn png(r: &Raster) -> Vec<u8> {
    imaging::encode(r, &ImageMeta::default(), &EncodeOptions::for_format(Format::Png).unwrap()).unwrap()
}

fn anim(frames: usize) -> AnimatedRaster {
    let mut a = AnimatedRaster::new(12, 8);
    for k in 0..frames {
        a.frames.push(AnimFrame::new(image(12, 8, k as u32 * 77), Delay::from_ms(50)));
    }
    a
}

fn animated(frames: usize, f: Format) -> Vec<u8> {
    imaging::encode_animated(&anim(frames), &EncodeOptions::for_format(f).unwrap()).unwrap()
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3))
}

/// A step that sleeps by image width (so items finish out of order), fails on width 23 and panics on width 25.
fn shuffle() -> Step {
    Step::Custom(CustomStep::new("shuffle", |r: Raster, m: ImageMeta| {
        let w = r.width();
        std::thread::sleep(Duration::from_millis(((w * 7) % 13) as u64));
        if w == 23 {
            return Err(ImagingError::new(ErrorKind::Invalid, "width 23 refused"));
        }
        if w == 25 {
            panic!("width 25");
        }
        Ok((r, m))
    }))
}

fn pipeline() -> Pipeline {
    Pipeline::new()
        .then(Step::AutoOrient)
        .then(shuffle())
        .then(Step::Resize { size: Size::LongEdge(16), only_shrink: true, options: Default::default() })
        .then(Step::Sharpen(Sharpen::default()))
}

/// 15 items: PNGs of widths 20 to 30 (23 fails, 25 panics), a broken file, a GIF, an APNG and an image.
fn inputs(dir: &Path) -> Vec<Input> {
    std::fs::create_dir_all(dir).unwrap();
    for k in 0..11u32 {
        std::fs::write(dir.join(format!("p{k:02}.png")), png(&image(20 + k, 10 + k % 3, k))).unwrap();
    }
    std::fs::write(dir.join("p11.png"), b"\x89PNG\r\n\x1a\nbroken").unwrap();
    vec![
        Input::Folder(FolderInput::new(dir)),
        Input::Bytes { name: "g.gif".into(), bytes: animated(3, Format::Gif) },
        Input::Bytes { name: "a.png".into(), bytes: animated(3, Format::Png) },
        Input::Image { name: "i.png".into(), raster: image(40, 20, 9), meta: ImageMeta::default() },
    ]
}

/// What a run did, comparable across runs into the same folder.
#[derive(Debug, PartialEq)]
struct Print {
    report: Report,
    files: Vec<(String, u64)>,
    seen: Vec<(usize, String)>,
    sunk: Vec<(usize, Option<String>, u64)>,
}

#[derive(Clone, Copy, Debug)]
enum Out {
    Folder,
    Memory,
    Sink,
}

fn run(input: &[Input], out: &Path, kind: Out, o: RunOptions, stop_on_error: bool) -> Print {
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out).unwrap();
    // One existing output, skipped.
    std::fs::write(out.join("p01.png"), b"old").unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sunk = Arc::new(Mutex::new(Vec::new()));
    let (s1, s2) = (seen.clone(), sunk.clone());
    let output = match kind {
        Out::Folder => Output::Folder(OutputFolder::new(out)),
        Out::Memory => Output::Memory,
        Out::Sink => Output::Sink(Arc::new(move |i: &ItemResult, o: &ItemOutput| {
            let b = o.bytes.as_deref().unwrap_or_default();
            s2.lock().unwrap().push((i.index, o.name.clone(), fnv(b)));
            if i.index == 4 {
                return Err(ImagingError::new(ErrorKind::Invalid, "sink refused item 4"));
            }
            Ok(())
        })),
    };
    let mut b = Batch {
        format: OutputFormat::ByInput {
            map: vec![(Format::Gif, EncodeOptions::for_format(Format::Gif).unwrap())],
            fallback: EncodeOptions::for_format(Format::Png).unwrap(),
        },
        existing: Existing::Skip,
        ..Batch::new(pipeline(), output)
    };
    b.inputs = input.to_vec();
    let o = RunOptions {
        stop_on_error,
        on_item: Some(Arc::new(move |r: &ItemResult| {
            let s = match &r.status {
                ItemStatus::Failed(e) => format!("failed: {}", e.message),
                s => format!("{s:?}"),
            };
            s1.lock().unwrap().push((r.index, s));
        })),
        ..o
    };
    let report = b.run(&o);
    let p = o.progress.snapshot();
    assert_eq!((p.in_flight, p.bytes_in_flight), (0, 0), "nothing left in flight");
    assert_eq!(p.finished, report.items.len());
    let files = listing(out).into_iter().map(|f| (f.clone(), fnv(&std::fs::read(out.join(&f)).unwrap()))).collect();
    let seen = seen.lock().unwrap().clone();
    let sunk = sunk.lock().unwrap().clone();
    Print { report, files, seen, sunk }
}

/// Thread counts, `in_flight` and budgets: a tiny one (everything alone), one below the biggest image's estimate
/// (that one alone, the small ones together), and the default.
const CONFIGS: [(usize, usize, u64); 6] =
    [(1, 0, 2 << 30), (4, 0, 2 << 30), (8, 3, 2 << 30), (4, 4, 1), (6, 0, 6000), (2, 5, 2 << 30)];

fn opts((threads, in_flight, budget): (usize, usize, u64)) -> RunOptions {
    RunOptions { threads, in_flight, max_in_flight_bytes: budget, ..RunOptions::default() }
}

#[test]
fn same_results_whatever_the_threads() {
    let tmp = Tmp::new("same");
    let input = inputs(&tmp.join("in"));
    let out = tmp.join("out");
    for kind in [Out::Folder, Out::Memory, Out::Sink] {
        for stop in [false, true] {
            let first = run(&input, &out, kind, opts(CONFIGS[0]), stop);
            if !stop {
                let r = &first.report;
                assert_eq!(r.items.len(), 15, "{kind:?}");
                let panicked = r.items.iter().find(|i| i.name == "p05.png").unwrap();
                match &panicked.status {
                    ItemStatus::Failed(e) => assert_eq!(e.message, "step 1 (shuffle): panicked: width 25"),
                    s => panic!("{s:?}"),
                }
                assert_eq!(panicked.step, Some(1));
                if matches!(kind, Out::Folder) {
                    assert!(r.items[1].status == ItemStatus::Skipped(imaging::batch::SkipReason::Exists));
                }
            }
            for c in &CONFIGS[1..] {
                let p = run(&input, &out, kind, opts(*c), stop);
                assert_eq!(p, first, "{kind:?} stop_on_error {stop} {c:?}");
            }
        }
    }
}

#[test]
fn stop_on_error_writes_up_to_the_failure() {
    let tmp = Tmp::new("stop");
    let input = inputs(&tmp.join("in"));
    let out = tmp.join("out");
    for c in CONFIGS {
        let p = run(&input, &out, Out::Folder, opts(c), true);
        // Item 3 (width 23) fails: 0 and 2 written, 1 skipped (it existed), nothing after.
        let names: Vec<&str> = p.files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, ["p00.png", "p01.png", "p02.png"], "{c:?}");
        assert_eq!(p.report.summary(), "15 items: 2 done, 1 skipped, 1 failed, 11 not run", "{c:?}");
        assert_eq!(p.seen.len(), 15);
    }
}

/// Runs a batch whose custom step records how many items are inside it at once, and the progress it sees.
fn concurrency(input: Vec<Input>, o: RunOptions) -> (Report, usize, Vec<(u32, usize, u64)>) {
    let now = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let progress = o.progress.clone();
    let (n, m, s) = (now.clone(), most.clone(), seen.clone());
    let step = CustomStep::new("watch", move |r: Raster, meta: ImageMeta| {
        let k = n.fetch_add(1, Ordering::SeqCst) + 1;
        m.fetch_max(k, Ordering::SeqCst);
        let p = progress.snapshot();
        s.lock().unwrap().push((r.width(), p.in_flight, p.bytes_in_flight));
        std::thread::sleep(Duration::from_millis(15));
        n.fetch_sub(1, Ordering::SeqCst);
        Ok((r, meta))
    });
    let mut b = Batch::new(Pipeline::new().then(Step::Custom(step)), Output::Memory);
    b.inputs = input;
    let r = b.run(&o);
    let seen = seen.lock().unwrap().clone();
    (r, most.load(Ordering::SeqCst), seen)
}

fn bytes_input(name: &str, b: Vec<u8>) -> Input {
    Input::Bytes { name: name.into(), bytes: b }
}

#[test]
fn memory_budget_and_progress() {
    let small = |k: u32| bytes_input(&format!("s{k}.png"), png(&image(20, 10, k)));
    let big = bytes_input("big.png", png(&image(200, 100, 1)));
    let input: Vec<Input> = (0..3).map(small).chain([big]).chain((3..6).map(small)).collect();
    // A small image is estimated at 3 x 20 x 10 x 3 = 1800 bytes, the big one at 180 000.
    let o = RunOptions { threads: 8, in_flight: 4, max_in_flight_bytes: 4000, ..RunOptions::default() };
    let (r, most, seen) = concurrency(input.clone(), o);
    assert_eq!(r.totals.done, 7);
    assert!(most <= 2, "at most two small images fit: {most}");
    for &(w, in_flight, bytes) in &seen {
        if w == 200 {
            // Alone: made items waiting for their commit still count while held in memory, but none can be
            // admitted beside it, as nothing fits once it is charged.
            assert!(bytes >= 180_000, "{bytes}");
        } else {
            assert!(bytes <= 4000, "{bytes}");
        }
        assert!(in_flight <= 4);
    }
    // A budget of one byte: every item alone.
    let o = RunOptions { threads: 8, in_flight: 4, max_in_flight_bytes: 1, ..RunOptions::default() };
    let (_, most, _) = concurrency(input.clone(), o);
    assert_eq!(most, 1);
    // The default budget: never more than in_flight at once.
    let o = RunOptions { threads: 8, in_flight: 3, ..RunOptions::default() };
    let (_, most, seen) = concurrency(input, o);
    assert!(most <= 3);
    assert!(seen.iter().all(|s| s.1 <= 3));
}

#[test]
fn estimates_from_headers() {
    let input = vec![
        bytes_input("still.png", png(&image(20, 10, 1))),
        bytes_input("g.gif", animated(2, Format::Gif)),
        bytes_input("a.png", animated(3, Format::Png)),
        Input::Image { name: "i.png".into(), raster: image(40, 20, 2), meta: ImageMeta::default() },
        Input::Animation { name: "m.gif".into(), animation: anim(4) },
    ];
    let o = RunOptions { threads: 1, ..RunOptions::default() };
    let (r, _, seen) = concurrency(input, o);
    assert_eq!(r.totals.done, 5);
    // One at a time: the item's own estimate. The GIF and APNG are read whole (PNG and GIF hold animations), so
    // every composed RGBA canvas counts; the custom step runs once per frame.
    let mut got: Vec<(u32, u64)> = seen.iter().map(|s| (s.0, s.2)).collect();
    got.dedup();
    assert_eq!(got, [(20, 1800), (12, 3 * 2 * 12 * 8 * 4), (12, 3 * 3 * 12 * 8 * 4), (40, 7200), (12, 3 * 4 * 384)]);
}

#[test]
fn progress_readable_while_running() {
    let input: Vec<Input> = (0..12).map(|k| bytes_input(&format!("{k}.png"), png(&image(30, 20, k)))).collect();
    let o = RunOptions { threads: 4, in_flight: 2, ..RunOptions::default() };
    let progress = o.progress.clone();
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    let watcher = std::thread::spawn(move || {
        let mut most = 0;
        let mut last = 0;
        while !d.load(Ordering::SeqCst) {
            let s = progress.snapshot();
            assert!(s.finished >= last, "finished never goes back");
            last = s.finished;
            most = most.max(s.in_flight);
            std::thread::sleep(Duration::from_micros(200));
        }
        most
    });
    let (r, _, _) = concurrency(input, o);
    done.store(true, Ordering::SeqCst);
    let most = watcher.join().unwrap();
    assert_eq!(r.totals.done, 12);
    assert!(most <= 2, "{most}");
}

#[test]
fn panics_become_failures() {
    let tmp = Tmp::new("panic");
    let input: Vec<Input> = (0..5).map(|k| bytes_input(&format!("{k}.png"), png(&image(30, 20, k)))).collect();
    for threads in [1, 4] {
        // A sink that panics on item 1.
        let sink = Output::Sink(Arc::new(|i: &ItemResult, _: &ItemOutput| {
            if i.index == 1 {
                panic!("sink {}", i.index);
            }
            Ok(())
        }));
        let mut b = Batch::new(Pipeline::new(), sink);
        b.inputs = input.clone();
        let r = b.run(&RunOptions { threads, ..RunOptions::default() });
        match &r.items[1].status {
            ItemStatus::Failed(e) => assert_eq!(e.message, "the sink panicked: sink 1"),
            s => panic!("{s:?}"),
        }
        assert_eq!(r.summary(), "5 items: 4 done, 1 failed");
        // on_item panics on item 2: that item fails; with stop_on_error nothing after it is written.
        let out = tmp.join(&format!("out{threads}"));
        let mut b = Batch::new(Pipeline::new(), Output::Folder(OutputFolder::new(&out)));
        b.inputs = input.clone();
        let o = RunOptions {
            threads,
            stop_on_error: true,
            on_item: Some(Arc::new(|r: &ItemResult| assert_ne!(r.index, 2, "on_item refuses item 2"))),
            ..RunOptions::default()
        };
        let r = b.run(&o);
        match &r.items[2].status {
            ItemStatus::Failed(e) => assert!(e.message.starts_with("on_item panicked: "), "{}", e.message),
            s => panic!("{s:?}"),
        }
        assert_eq!(r.summary(), "5 items: 2 done, 1 failed, 2 not run");
        // Item 2's file was written before on_item was called; nothing after it.
        assert_eq!(listing(&out), ["0.png", "1.png", "2.png"]);
        assert_eq!(o.progress.snapshot().failed, 1);
    }
}

/// `{index:2}.png` names for items `0..n`.
fn first(n: usize) -> Vec<String> {
    (0..n).map(|k| format!("{k:02}.png")).collect()
}

#[test]
fn failing_and_cancelling_mid_run_leave_nothing_partial() {
    let tmp = Tmp::new("cancel");
    let input: Vec<Input> = (0..24).map(|k| bytes_input(&format!("{k}.png"), png(&image(30 + k, 20, k)))).collect();
    let out = tmp.join("out");
    let folder = || {
        Output::Folder(OutputFolder {
            template: Template::parse("{index:2}.{ext}").unwrap(),
            ..OutputFolder::new(&out)
        })
    };
    for (threads, in_flight) in [(1, 0), (4, 0), (8, 6), (3, 3)] {
        // Cancel from inside item 9's processing, several items in flight.
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let step = CustomStep::new("cancel at 39", move |r: Raster, m: ImageMeta| {
            std::thread::sleep(Duration::from_millis(((r.width() * 5) % 7) as u64));
            if r.width() == 39 {
                s.store(true, Ordering::SeqCst);
            }
            Ok((r, m))
        });
        let _ = std::fs::remove_dir_all(&out);
        let mut b = Batch::new(Pipeline::new().then(Step::Custom(step)), folder());
        b.inputs = input.clone();
        let o = RunOptions { threads, in_flight, cancel: Some(stop), ..RunOptions::default() };
        let r = b.run(&o);
        assert!(r.cancelled);
        let files = listing(&out);
        assert!(files.len() <= 9, "{files:?}");
        assert_eq!(files, first(files.len()), "only whole files, in order, no temporary ones ({threads})");
        assert_eq!(r.totals.done, files.len());
        assert_eq!(r.totals.not_run, 24 - files.len());
        // A failure at item 10 with stop_on_error: items 0 to 9 written, nothing else.
        let step = CustomStep::new("fail at 40", |r: Raster, m: ImageMeta| {
            std::thread::sleep(Duration::from_millis(((r.width() * 5) % 7) as u64));
            match r.width() {
                40 => Err(ImagingError::new(ErrorKind::Invalid, "no")),
                _ => Ok((r, m)),
            }
        });
        let _ = std::fs::remove_dir_all(&out);
        let mut b = Batch::new(Pipeline::new().then(Step::Custom(step)), folder());
        b.inputs = input.clone();
        let r = b.run(&RunOptions { threads, in_flight, stop_on_error: true, ..RunOptions::default() });
        assert_eq!(listing(&out), first(10), "{threads}");
        assert_eq!(r.summary(), "24 items: 10 done, 1 failed, 13 not run");
        // A write that fails (a folder where item 5's file should go): no temporary file stays.
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(out.join("05.png")).unwrap();
        let mut b = Batch { existing: Existing::Replace, ..Batch::new(Pipeline::new(), folder()) };
        b.inputs = input.clone();
        let r = b.run(&RunOptions { threads, in_flight, ..RunOptions::default() });
        assert_eq!(r.totals.failed, 1);
        let mut want = first(24);
        want.remove(5);
        assert_eq!(listing(&out), want);
    }
}
