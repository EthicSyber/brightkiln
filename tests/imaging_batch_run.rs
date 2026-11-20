//! Batch runs (`imaging::batch::Batch`): inputs, templates, output formats, existing files, animations, dry runs,
//! ordered results, failures and cancelling, all in temporary folders.

use brightkiln::imaging::batch::{
    AnimationIn, AnimationOut, ApplyOptions, Batch, DryRun, Existing, FolderInput, Input, ItemOutput, ItemResult,
    ItemStatus, Output, OutputFolder, OutputFormat, Pipeline, Report, RunOptions, Select, Size, SkipReason, Step,
    Template,
};
use brightkiln::imaging::filter::Sharpen;
use brightkiln::imaging::{
    self, AnimFrame, AnimatedRaster, Delay, EncodeOptions, ErrorKind, Format, ImageMeta, OpenOptions, Orientation,
    PixelFormat, Raster,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A temporary folder, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_batch_{tag}_{}_{n}", std::process::id()));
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

/// Every file under `dir`, as relative paths with `/`, sorted.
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

/// A deterministic RGB image with more than 256 colours.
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

fn gif(frames: usize) -> Vec<u8> {
    imaging::encode_animated(&anim(frames), &EncodeOptions::for_format(Format::Gif).unwrap()).unwrap()
}

fn resize_sharpen() -> Pipeline {
    Pipeline::new()
        .then(Step::AutoOrient)
        .then(Step::Resize { size: Size::LongEdge(16), only_shrink: true, options: Default::default() })
        .then(Step::Sharpen(Sharpen::default()))
}

fn folder(out: &Path, template: &str) -> Output {
    Output::Folder(OutputFolder { template: Template::parse(template).unwrap(), ..OutputFolder::new(out) })
}

fn statuses(r: &Report) -> Vec<&ItemStatus> {
    r.items.iter().map(|i| &i.status).collect()
}

fn failed(i: &ItemResult) -> &imaging::ImagingError {
    match &i.status {
        ItemStatus::Failed(e) => e,
        s => panic!("item {} is {s:?}, not failed", i.index),
    }
}

fn one(threads: usize) -> RunOptions {
    RunOptions { threads, ..RunOptions::default() }
}

#[test]
fn template_parsing() {
    let t = Template::parse("a{{b}}/{dir}/{index:4}_{frame:2}").unwrap();
    assert_eq!(t.text(), "a{{b}}/{dir}/{index:4}_{frame:2}");
    let bad = [
        ("", 1, "the template is empty"),
        ("{stem", 1, "{ is not closed (write {{ for a brace)"),
        ("ab}c", 3, "} without { (write }} for a brace)"),
        ("x{nope}", 2, "unknown field {nope}"),
        ("{width:3}", 1, "only {index} and {frame} take a width, not {width:3}"),
        ("{index:0}", 1, "the width in {index:0} must be a number from 1 to 20"),
        ("{index:21}", 1, "the width in {index:21} must be a number from 1 to 20"),
        ("{index:+3}", 1, "the width in {index:+3} must be a number from 1 to 20"),
        ("/{name}", 1, "a name may not start with / (it must stay in the output folder)"),
        ("{name}/", 7, "a name may not end with /"),
        ("a/../{name}", 3, "a name may not have a .. part (it must stay in the output folder)"),
        ("./{name}", 1, "a name may not have a . part (it must stay in the output folder)"),
        ("é\\{name}", 2, "a name may not hold \\ (use / between folders)"),
        ("{stem}{x", 7, "{ is not closed (write {{ for a brace)"),
    ];
    for (text, col, msg) in bad {
        let e = Template::parse(text).unwrap_err();
        assert_eq!((e.column, e.message.as_str()), (col, msg), "{text}");
    }
    // A part holding a field may look like .. once filled in only if the field is empty: checked per item.
    assert!(Template::parse("..{stem}").is_ok());
}

#[test]
fn fields_fill_in() {
    let tmp = Tmp::new("fields");
    let input = tmp.join("in");
    std::fs::create_dir_all(input.join("sub")).unwrap();
    std::fs::write(input.join("sub/Pic.One.PNG"), png(&image(30, 20, 1))).unwrap();
    let out = tmp.join("out");
    let t =
        "{dir}/{stem}-{name}-{src_ext}-{ext}-{format}-{index}-{index:3}-{width}x{height}-{frame}-{frame:2}{{}}.{ext}";
    let b = Batch::new(Pipeline::new(), folder(&out, t))
        .input(Input::Folder(FolderInput::new(&input)))
        .input(Input::Bytes { name: "b.qoi".into(), bytes: png(&image(5, 4, 2)) });
    let b = Batch { format: OutputFormat::Fixed(EncodeOptions::Qoi), ..b };
    let r = b.run(&one(1));
    assert_eq!(statuses(&r), [&ItemStatus::Done, &ItemStatus::Done], "{r:?}");
    assert_eq!(
        listing(&out),
        ["b-b.qoi-qoi-qoi-QOI-1-001-5x4-0-00{}.qoi", "sub/Pic.One-Pic.One.PNG-PNG-qoi-QOI-0-000-30x20-0-00{}.qoi"]
    );
    assert_eq!(r.items[0].dir, "sub");
    assert_eq!(r.items[0].format, Some(Format::Png));
    let o = &r.items[0].outputs[0];
    assert_eq!(o.name.as_deref(), Some("sub/Pic.One-Pic.One.PNG-PNG-qoi-QOI-0-000-30x20-0-00{}.qoi"));
    assert_eq!(o.path.as_deref(), Some(out.join(o.name.as_ref().unwrap()).as_path()));
    assert_eq!((o.format, o.width, o.height, o.frame), (Format::Qoi, 30, 20, None));
    assert_eq!(o.size, std::fs::metadata(o.path.as_ref().unwrap()).unwrap().len());
    assert_eq!(r.totals.bytes, r.items.iter().map(|i| i.outputs[0].size).sum::<u64>());
}

#[test]
fn folder_listing() {
    let tmp = Tmp::new("list");
    let d = tmp.join("in");
    for sub in ["b", "a", "a/z", ".hid", "C"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    let p = png(&image(4, 4, 3));
    for f in ["b/1.png", "a/2.png", "a/z/3.png", ".hid/4.png", "C/5.png", "a.png", ".x.png", "Z.png", "noext"] {
        std::fs::write(d.join(f), &p).unwrap();
    }
    std::fs::write(d.join("text.png"), b"not an image").unwrap();
    std::fs::write(d.join("notes.txt"), b"hello").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.join("a.png"), d.join("link.png")).unwrap();
        std::os::unix::fs::symlink(d.join("a"), d.join("linkdir")).unwrap();
    }
    let names = |f: FolderInput| {
        let b = Batch { animation_in: AnimationIn::Keep, ..Batch::new(Pipeline::new(), Output::Memory) };
        let r = b.input(Input::Folder(f)).run(&RunOptions { dry_run: DryRun::Plan, ..one(1) });
        let v: Vec<String> = r
            .items
            .iter()
            .map(|i| if i.dir.is_empty() { i.name.clone() } else { format!("{}/{}", i.dir, i.name) })
            .collect();
        (v, r.ignored)
    };
    // Sorted by path bytes: upper case first, folders where their name sorts. (No names that differ only in case:
    // macOS disks ignore case.)
    let (v, ignored) = names(FolderInput::new(&d));
    assert_eq!(v, ["C/5.png", "Z.png", "a.png", "a/2.png", "a/z/3.png", "b/1.png", "noext"]);
    assert_eq!(ignored, 2); // text.png, notes.txt
    let (v, _) = names(FolderInput { recursive: false, ..FolderInput::new(&d) });
    assert_eq!(v, ["Z.png", "a.png", "noext"]);
    let (v, _) =
        names(FolderInput { select: Select::Extensions(vec!["PNG".into(), ".txt".into()]), ..FolderInput::new(&d) });
    assert_eq!(v, ["C/5.png", "Z.png", "a.png", "a/2.png", "a/z/3.png", "b/1.png", "notes.txt", "text.png"]);
    let (v, ignored) = names(FolderInput { select: Select::All, recursive: false, ..FolderInput::new(&d) });
    assert_eq!(v, ["Z.png", "a.png", "noext", "notes.txt", "text.png"]);
    assert_eq!(ignored, 0);
    let (v, _) = names(FolderInput { hidden: true, recursive: false, ..FolderInput::new(&d) });
    assert_eq!(v, [".x.png", "Z.png", "a.png", "noext"]);
    let (v, _) = names(FolderInput { hidden: true, ..FolderInput::new(&d) });
    assert!(v.contains(&".hid/4.png".to_string()));
    #[cfg(unix)]
    {
        // Links followed: link.png is a.png (given twice, so dropped), linkdir is folder a (read once).
        let b = Batch::new(Pipeline::new(), Output::Memory)
            .input(Input::Folder(FolderInput { links: true, ..FolderInput::new(&d) }));
        let r = b.run(&RunOptions { dry_run: DryRun::Plan, ..one(1) });
        assert_eq!(r.items.len(), 7, "{:?}", r.items.iter().map(|i| &i.name).collect::<Vec<_>>());
        assert_eq!(r.warnings.len(), 1);
        assert!(
            r.warnings[0].message.ends_with("is given more than once; it runs once, as item 2"),
            "{:?}",
            r.warnings
        );
    }
    // Every non-image fails with Select::All, as an item.
    let b = Batch::new(Pipeline::new(), Output::Memory).input(Input::Folder(FolderInput {
        select: Select::All,
        recursive: false,
        ..FolderInput::new(&d)
    }));
    let r = b.run(&one(1));
    assert_eq!(failed(&r.items[3]).to_string(), "not an image file of a known format at byte 0");
    assert_eq!(r.totals.failed, 2);
    // A missing folder stops the run.
    let r =
        Batch::new(Pipeline::new(), Output::Memory).input(Input::Folder(FolderInput::new(tmp.join("no")))).run(&one(1));
    assert_eq!(r.error.as_ref().unwrap().kind, ErrorKind::Io);
    assert!(r.items.is_empty());
}

#[test]
fn duplicates_run_once() {
    let tmp = Tmp::new("dup");
    let a = tmp.join("a.png");
    std::fs::write(&a, png(&image(6, 6, 1))).unwrap();
    let again = tmp.join(".").join("a.png");
    let b = Batch::new(Pipeline::new(), Output::Memory)
        .input(Input::File(a.clone()))
        .input(Input::Files(vec![again.clone(), a.clone()]))
        .input(Input::Folder(FolderInput::new(&tmp.0)));
    let r = b.run(&one(1));
    assert_eq!(r.items.len(), 1);
    assert_eq!(r.warnings.len(), 3);
    assert_eq!(r.warnings[0].message, format!("{} is given more than once; it runs once, as item 0", again.display()));
}

/// What a batch of one file must give: the steps and the encoder called by hand.
fn by_hand(file: &[u8], p: &Pipeline, enc: &EncodeOptions) -> Vec<u8> {
    let o = imaging::decode(file, &OpenOptions { apply_orientation: false, ..OpenOptions::default() }).unwrap();
    let a = p.apply(&o.raster, &o.meta, &ApplyOptions::default()).unwrap();
    imaging::encode(&a.raster, &a.meta, enc).unwrap()
}

#[test]
fn one_image_matches_by_hand() {
    let tmp = Tmp::new("hand");
    let meta = ImageMeta { orientation: Orientation::Rotate90, ..ImageMeta::default() };
    let pngo = EncodeOptions::for_format(Format::Png).unwrap();
    let file = imaging::encode(&image(40, 24, 9), &meta, &pngo).unwrap();
    std::fs::write(tmp.join("p.png"), &file).unwrap();
    let pipe = resize_sharpen();
    for enc in [pngo.clone(), EncodeOptions::WebP(Default::default()), EncodeOptions::Qoi] {
        let out = tmp.join(&format!("out_{}", enc.format().name()));
        let b = Batch {
            format: OutputFormat::Fixed(enc.clone()),
            ..Batch::new(pipe.clone(), folder(&out, "{stem}.{ext}"))
        }
        .input(Input::File(tmp.join("p.png")));
        let r = b.run(&one(2));
        assert_eq!(r.items[0].status, ItemStatus::Done);
        let got = std::fs::read(out.join(format!("p.{}", enc.format().extension()))).unwrap();
        assert_eq!(got, by_hand(&file, &pipe, &enc), "{}", enc.format().name());
        // Turned by AutoOrient: 40 x 24 turned is 24 x 40, then the long edge to 16.
        assert_eq!((r.items[0].outputs[0].width, r.items[0].outputs[0].height), (10, 16));
    }
    // Without AutoOrient the stored orientation is kept (files are opened without turning).
    let r = Batch::new(Pipeline::new(), Output::Memory).input(Input::File(tmp.join("p.png"))).run(&one(1));
    let o = &r.items[0].outputs[0];
    assert_eq!((o.width, o.height), (40, 24));
    let back = imaging::decode(o.bytes.as_ref().unwrap(), &OpenOptions::default()).unwrap();
    assert_eq!((back.raster.width(), back.raster.height()), (24, 40));
    // In memory and through a sink: the same bytes.
    let r = Batch::new(pipe.clone(), Output::Memory)
        .input(Input::Bytes { name: "x".into(), bytes: file.clone() })
        .run(&one(1));
    assert_eq!(r.items[0].outputs[0].bytes.as_deref(), Some(&by_hand(&file, &pipe, &pngo)[..]));
}

#[test]
fn output_formats() {
    let tmp = Tmp::new("fmt");
    let img = image(9, 7, 4);
    let bmp = imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::Bmp(Default::default())).unwrap();
    let inputs = vec![
        Input::Bytes { name: "a.png".into(), bytes: png(&img) },
        Input::Bytes { name: "b.bmp".into(), bytes: bmp },
        Input::Bytes {
            name: "c.pfm".into(),
            bytes: imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::Pfm).unwrap(),
        },
        Input::Image { name: "d".into(), raster: img.clone(), meta: ImageMeta::default() },
    ];
    let run = |f: OutputFormat| {
        let mut b = Batch { format: f, ..Batch::new(Pipeline::new(), Output::Memory) };
        b.inputs = inputs.clone();
        b.run(&one(1))
            .items
            .iter()
            .map(|i| (i.outputs[0].format, i.outputs[0].name.clone().unwrap()))
            .collect::<Vec<_>>()
    };
    let qoi = EncodeOptions::Qoi;
    assert_eq!(
        run(OutputFormat::default()),
        [
            (Format::Png, "a.png".to_string()),
            (Format::Bmp, "b.bmp".into()),
            (Format::Pnm, "c.pfm".into()),
            (Format::Png, "d.png".into())
        ]
    );
    assert_eq!(
        run(OutputFormat::ByInput { map: vec![(Format::Png, qoi.clone())], fallback: EncodeOptions::Pnm }),
        [
            (Format::Qoi, "a.qoi".to_string()),
            (Format::Pnm, "b.pnm".into()),
            (Format::Pnm, "c.pnm".into()),
            (Format::Pnm, "d.pnm".into())
        ]
    );
    assert!(run(OutputFormat::Fixed(qoi)).iter().all(|(f, _)| *f == Format::Qoi));
    // A JPEG input with SameAsInput uses the fallback (JPEG is not written yet): its header is enough to plan.
    let jpeg_head = {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0];
        v.extend([0u8; 40]);
        v
    };
    let b = Batch::new(Pipeline::new(), Output::Memory).input(Input::Bytes { name: "j.jpg".into(), bytes: jpeg_head });
    let r = b.run(&RunOptions { dry_run: DryRun::Plan, ..one(1) });
    assert_eq!(r.items[0].format, Some(Format::Jpeg));
    assert_eq!(r.items[0].outputs[0].name.as_deref(), Some("j.png"));
    drop(tmp);
}

#[test]
fn collisions_and_names() {
    let tmp = Tmp::new("coll");
    let d = tmp.join("in");
    std::fs::create_dir_all(d.join("x")).unwrap();
    std::fs::write(d.join("A.png"), png(&image(4, 4, 1))).unwrap();
    std::fs::write(d.join("x/a.png"), png(&image(4, 4, 2))).unwrap();
    let out = tmp.join("out");
    let run = |o: Output| Batch::new(Pipeline::new(), o).input(Input::Folder(FolderInput::new(&d))).run(&one(1));
    // ASCII case is ignored: A.png and x/a.png both give a.png.
    let r = run(folder(&out, "{stem}.{ext}"));
    assert_eq!(r.items[0].status, ItemStatus::Done);
    assert_eq!(failed(&r.items[1]).message, "the output name \"a.png\" is the same as item 0's");
    assert_eq!(listing(&out), ["A.png"]);
    // Sizes cannot tell names apart: refused before running.
    let r = run(folder(&tmp.join("out2"), "{width}x{height}.{ext}"));
    assert_eq!(failed(&r.items[1]).message, "the output name \"?x?.png\" is the same as item 0's");
    // keep_structure keeps them apart.
    let r = run(Output::Folder(OutputFolder { keep_structure: true, ..OutputFolder::new(tmp.join("out3")) }));
    assert_eq!(r.totals.done, 2);
    assert_eq!(listing(&tmp.join("out3")), ["A.png", "x/a.png"]);
    // Names known only after processing are checked as they are written.
    let b = Batch::new(Pipeline::new(), folder(&tmp.join("out4"), "{stem}{width}.{ext}"))
        .input(Input::Image { name: "a1".into(), raster: image(23, 2, 1), meta: ImageMeta::default() })
        .input(Input::Image { name: "a12".into(), raster: image(3, 2, 1), meta: ImageMeta::default() });
    let r = b.run(&one(1));
    assert_eq!(failed(&r.items[1]).message, "the output name \"a123.png\" is the same as item 0's");
    // Names from fields that leave the folder fail their item.
    let b = Batch::new(Pipeline::new(), folder(&tmp.join("out5"), "{stem}/{name}"))
        .input(Input::Image { name: "..".into(), raster: image(2, 2, 1), meta: ImageMeta::default() })
        .input(Input::Image { name: "ok".into(), raster: image(2, 2, 1), meta: ImageMeta::default() })
        .input(Input::Image { name: "".into(), raster: image(2, 2, 1), meta: ImageMeta::default() });
    let r = b.run(&one(1));
    assert_eq!(
        failed(&r.items[0]).message,
        "the output name \"/..\" has a . or .. part (names stay in the output folder)"
    );
    assert_eq!(r.items[1].status, ItemStatus::Done);
    assert_eq!(failed(&r.items[2]).message, "the output name \"/\" is empty");
    assert_eq!(listing(&tmp.join("out5")), ["ok/ok"]);
}

#[test]
fn existing_files() {
    let tmp = Tmp::new("exist");
    let src = tmp.join("in");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(&image(8, 8, 1))).unwrap();
    std::fs::write(src.join("b.png"), png(&image(8, 8, 2))).unwrap();
    let out = tmp.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("a.qoi"), b"old").unwrap();
    let run = |ex: Existing| {
        let b = Batch {
            existing: ex,
            format: OutputFormat::Fixed(EncodeOptions::Qoi),
            ..Batch::new(Pipeline::new(), folder(&out, "{stem}.{ext}"))
        };
        b.input(Input::Folder(FolderInput::new(&src))).run(&one(1))
    };
    let r = run(Existing::Error);
    assert_eq!(failed(&r.items[0]).message, format!("the output {} exists", out.join("a.qoi").display()));
    assert_eq!(r.items[1].status, ItemStatus::Done);
    assert_eq!(std::fs::read(out.join("a.qoi")).unwrap(), b"old");
    std::fs::remove_file(out.join("b.qoi")).unwrap();
    let r = run(Existing::Skip);
    assert_eq!(statuses(&r), [&ItemStatus::Skipped(SkipReason::Exists), &ItemStatus::Done]);
    assert!(r.items[0].outputs.is_empty());
    assert_eq!(std::fs::read(out.join("a.qoi")).unwrap(), b"old");
    // Both outputs are newer than their inputs now.
    let r = run(Existing::SkipUpToDate);
    assert_eq!(statuses(&r), [&ItemStatus::Skipped(SkipReason::UpToDate); 2]);
    // An input touched later is out of date.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(src.join("b.png"), png(&image(8, 8, 3))).unwrap();
    let r = run(Existing::SkipUpToDate);
    assert_eq!(statuses(&r), [&ItemStatus::Skipped(SkipReason::UpToDate), &ItemStatus::Done]);
    let r = run(Existing::Replace);
    assert_eq!(r.totals.done, 2);
    assert_ne!(std::fs::read(out.join("a.qoi")).unwrap(), b"old");
    assert_eq!(listing(&out), ["a.qoi", "b.qoi"]);
}

#[test]
fn inputs_are_not_overwritten() {
    let tmp = Tmp::new("own");
    let a = tmp.join("a.png");
    let b = tmp.join("b.png");
    std::fs::write(&a, png(&image(8, 8, 1))).unwrap();
    std::fs::write(&b, png(&image(8, 8, 2))).unwrap();
    let before = std::fs::read(&a).unwrap();
    let pipe =
        Pipeline::new().then(Step::Resize { size: Size::Width(4), only_shrink: false, options: Default::default() });
    let run = |ex: Existing, t: &str| {
        Batch { existing: ex, ..Batch::new(pipe.clone(), folder(&tmp.0, t)) }
            .input(Input::Files(vec![a.clone(), b.clone()]))
            .run(&one(1))
    };
    for ex in [Existing::Error, Existing::Skip, Existing::SkipUpToDate] {
        let r = run(ex, "{name}");
        let m = format!("the output {} is the item's own input (only Existing::Replace writes over it)", a.display());
        assert_eq!(failed(&r.items[0]).message, m);
    }
    assert_eq!(std::fs::read(&a).unwrap(), before);
    // Another item's input: always refused, Replace too (item 0's output a.png is item 1's input).
    let bmp = imaging::encode(&image(8, 8, 5), &ImageMeta::default(), &EncodeOptions::Bmp(Default::default())).unwrap();
    let to_qoi = OutputFormat::ByInput {
        map: vec![(Format::Png, EncodeOptions::Qoi)],
        fallback: EncodeOptions::for_format(Format::Png).unwrap(),
    };
    let r = Batch {
        existing: Existing::Replace,
        format: to_qoi,
        ..Batch::new(pipe.clone(), folder(&tmp.0, "{stem}.{ext}"))
    }
    .input(Input::Bytes { name: "a.bmp".into(), bytes: bmp })
    .input(Input::File(a.clone()))
    .run(&RunOptions { dry_run: DryRun::Plan, ..one(1) });
    assert_eq!(failed(&r.items[0]).message, format!("the output {} is item 1's input", a.display()));
    assert_eq!(r.items[1].status, ItemStatus::Planned);
    // Replace writes over its own input.
    let r = run(Existing::Replace, "{name}");
    assert_eq!(r.totals.done, 2);
    assert_eq!(imaging::decode(&std::fs::read(&a).unwrap(), &OpenOptions::default()).unwrap().raster.width(), 4);
    assert_eq!(listing(&tmp.0), ["a.png", "b.png"]);
}

#[test]
fn animations() {
    let tmp = Tmp::new("anim");
    let g = gif(3);
    let input = || Input::Bytes { name: "m.gif".into(), bytes: g.clone() };
    let pipe = Pipeline::new().then(Step::Invert(Default::default()));
    // Kept as an animation when the format holds one: the same as by hand.
    let b = Batch::new(pipe.clone(), Output::Memory).input(input());
    let r = b.run(&one(1));
    let opened =
        imaging::decode_animated(&g, &OpenOptions { apply_orientation: false, ..OpenOptions::default() }).unwrap();
    let hand = pipe.apply_animated(&opened.animation, &ApplyOptions::default()).unwrap();
    let hand = imaging::encode_animated(&hand, &EncodeOptions::for_format(Format::Gif).unwrap()).unwrap();
    assert_eq!(r.items[0].outputs[0].bytes.as_deref(), Some(&hand[..]));
    assert!(r.items[0].warnings.is_empty());
    // First frame only, with a warning, when the format cannot hold one (PNG can: APNG).
    let qoi_out = OutputFormat::Fixed(EncodeOptions::Qoi);
    let b = Batch { format: qoi_out.clone(), ..Batch::new(pipe.clone(), Output::Memory) }.input(input());
    let r = b.run(&one(1));
    assert_eq!(r.items[0].warnings[0].message, "the animation has 3 frames; only the first image is written");
    let still = imaging::decode(&g, &OpenOptions { apply_orientation: false, ..OpenOptions::default() }).unwrap();
    let hand = pipe.apply(&still.raster, &still.meta, &ApplyOptions::default()).unwrap();
    let hand = imaging::encode(&hand.raster, &hand.meta, &EncodeOptions::Qoi).unwrap();
    assert_eq!(r.items[0].outputs[0].bytes.as_deref(), Some(&hand[..]));
    // AnimationIn::FirstFrame: the same, without a warning.
    let r = Batch { animation_in: AnimationIn::FirstFrame, ..b.clone() }.run(&one(1));
    assert!(r.items[0].warnings.is_empty());
    assert_eq!(r.items[0].outputs[0].bytes.as_deref(), Some(&hand[..]));
    // Error.
    let r = Batch { animation_out: AnimationOut::Error, ..b.clone() }.run(&one(1));
    assert_eq!(failed(&r.items[0]).message, "QOI files cannot hold animations (AnimationOut::Error)");
    // Frames: each composed frame as a file.
    let out = tmp.join("frames");
    let b = Batch {
        format: qoi_out.clone(),
        animation_out: AnimationOut::Frames,
        ..Batch::new(pipe.clone(), folder(&out, "{stem}_{frame:3}.{ext}"))
    };
    let r = b
        .clone()
        .input(input())
        .input(Input::Image { name: "s".into(), raster: image(5, 5, 1), meta: ImageMeta::default() })
        .run(&one(1));
    assert_eq!(listing(&out), ["m_000.qoi", "m_001.qoi", "m_002.qoi", "s_000.qoi"]);
    assert_eq!(r.items[0].outputs.iter().map(|o| o.frame).collect::<Vec<_>>(), [Some(0), Some(1), Some(2)]);
    let canv: Vec<Raster> = pipe
        .apply_animated(&opened.animation, &ApplyOptions::default())
        .unwrap()
        .canvases(&Default::default())
        .unwrap()
        .map(|c| c.unwrap())
        .collect();
    for (k, c) in canv.iter().enumerate() {
        let f = imaging::decode(&std::fs::read(out.join(format!("m_{k:03}.qoi"))).unwrap(), &OpenOptions::default())
            .unwrap();
        assert_eq!(&f.raster, c);
    }
    // Frames needs {frame}.
    let b = Batch {
        animation_out: AnimationOut::Frames,
        ..Batch::new(pipe.clone(), folder(&tmp.join("x"), "{stem}.{ext}"))
    };
    let r = b.input(input()).run(&one(1));
    assert_eq!(r.error.as_ref().unwrap().message, "AnimationOut::Frames needs {frame} in the output template");
    assert_eq!(statuses(&r).len(), 1);
    assert!(!tmp.join("x").exists());
    // An animation in memory.
    let r = Batch::new(pipe.clone(), Output::Memory)
        .input(Input::Animation { name: "q".into(), animation: anim(2) })
        .run(&one(1));
    assert_eq!(r.items[0].outputs[0].format, Format::Png);
    let back =
        imaging::decode_animated(r.items[0].outputs[0].bytes.as_ref().unwrap(), &OpenOptions::default()).unwrap();
    assert_eq!(back.animation.frames.len(), 2);
}

#[test]
fn dry_runs() {
    let tmp = Tmp::new("dry");
    let src = tmp.join("in");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(&image(8, 6, 1))).unwrap();
    std::fs::write(src.join("b.png"), png(&image(8, 6, 2))).unwrap();
    let out = tmp.join("out");
    let b = Batch::new(resize_sharpen(), folder(&out, "{stem}.{ext}")).input(Input::Folder(FolderInput::new(&src)));
    let r = b.run(&RunOptions { dry_run: DryRun::Plan, ..one(1) });
    assert_eq!(statuses(&r), [&ItemStatus::Planned; 2]);
    assert_eq!(r.items[1].outputs[0].name.as_deref(), Some("b.png"));
    assert_eq!(r.items[1].outputs[0].size, 0);
    assert_eq!(r.summary(), "2 items: 2 planned");
    assert!(!out.exists());
    // Names that need the result are unknown in a plan.
    let b2 =
        Batch::new(resize_sharpen(), folder(&out, "{stem}_{width}.{ext}")).input(Input::Folder(FolderInput::new(&src)));
    assert_eq!(b2.run(&RunOptions { dry_run: DryRun::Plan, ..one(1) }).items[0].outputs[0].name, None);
    let r = b.run(&RunOptions { dry_run: DryRun::Process, ..one(1) });
    assert_eq!(statuses(&r), [&ItemStatus::Processed; 2]);
    assert!(r.items[0].outputs[0].size > 0 && r.items[0].outputs[0].bytes.is_none());
    assert!(!out.exists());
    let r = b.run(&one(1));
    assert_eq!(r.totals.done, 2);
    // A plan sees existing files.
    let r = b.run(&RunOptions { dry_run: DryRun::Plan, ..one(1) });
    assert_eq!(failed(&r.items[0]).message, format!("the output {} exists", out.join("a.png").display()));
}

fn mixed_inputs(dir: &Path) -> Vec<Input> {
    std::fs::create_dir_all(dir).unwrap();
    for k in 0..6u32 {
        std::fs::write(dir.join(format!("{k}.png")), png(&image(20 + k, 10, k))).unwrap();
    }
    std::fs::write(dir.join("3.png"), b"\x89PNG\r\n\x1a\nbroken").unwrap();
    vec![Input::Folder(FolderInput::new(dir)), Input::Bytes { name: "g.gif".into(), bytes: gif(2) }]
}

#[test]
fn order_and_stop_on_error() {
    let tmp = Tmp::new("order");
    let inputs = mixed_inputs(&tmp.join("in"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sunk = Arc::new(Mutex::new(Vec::new()));
    let (s1, s2) = (seen.clone(), sunk.clone());
    let sink = Output::Sink(Arc::new(move |i: &ItemResult, o: &ItemOutput| {
        s2.lock().unwrap().push((i.index, o.bytes.as_ref().map(|b| b.len())));
        if i.index == 4 {
            return Err(imaging::ImagingError::new(ErrorKind::Io, "sink full"));
        }
        Ok(())
    }));
    let mut b = Batch::new(resize_sharpen(), sink);
    b.inputs = inputs.clone();
    let o = RunOptions { on_item: Some(Arc::new(move |r: &ItemResult| s1.lock().unwrap().push(r.index))), ..one(1) };
    let r = b.run(&o);
    assert_eq!(*seen.lock().unwrap(), [0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(sunk.lock().unwrap().iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 2, 4, 5, 6]);
    assert!(sunk.lock().unwrap().iter().all(|s| s.1.is_some_and(|n| n > 0)));
    assert_eq!(failed(&r.items[4]).message, "sink full");
    assert!(r.items[4].outputs.is_empty());
    assert_eq!(failed(&r.items[3]).kind, ErrorKind::Format);
    assert_eq!(r.summary(), "7 items: 5 done, 2 failed");
    assert_eq!(o.progress.snapshot().finished, 7);
    assert_eq!(o.progress.snapshot().failed, 2);
    // stop_on_error: items 0 to 2 written, nothing after the failure at 3.
    let out = tmp.join("out");
    let mut b = Batch::new(resize_sharpen(), folder(&out, "{stem}.{ext}"));
    b.inputs = inputs.clone();
    let r = b.run(&RunOptions { stop_on_error: true, ..one(1) });
    assert_eq!(listing(&out), ["0.png", "1.png", "2.png"]);
    assert_eq!(r.summary(), "7 items: 3 done, 1 failed, 3 not run");
    assert!(r.items[3..].iter().skip(1).all(|i| i.status == ItemStatus::NotRun));
    assert_eq!(r.items[3].step, None);
    // A failing step says which, as Pipeline::apply does.
    let bad = Pipeline::new()
        .then(Step::AutoOrient)
        .then(Step::Crop(brightkiln::imaging::batch::Region::Rect(brightkiln::Rect { x: 9, y: 9, w: 4, h: 4 })));
    let img = image(3, 3, 1);
    let hand = bad.apply(&img, &ImageMeta::default(), &ApplyOptions::default()).unwrap_err();
    let r = Batch::new(bad, Output::Memory)
        .input(Input::Image { name: "a".into(), raster: img, meta: ImageMeta::default() })
        .run(&one(1));
    assert_eq!((r.items[0].step, failed(&r.items[0])), (Some(1), &hand));
}

#[test]
fn same_results_with_any_threads() {
    let tmp = Tmp::new("threads");
    let inputs = mixed_inputs(&tmp.join("in"));
    let mut reports = Vec::new();
    for (k, (threads, in_flight)) in [(1, 1), (4, 2), (3, 0)].into_iter().enumerate() {
        let out = tmp.join(&format!("out{k}"));
        let mut b = Batch {
            format: OutputFormat::Fixed(EncodeOptions::WebP(Default::default())),
            ..Batch::new(resize_sharpen(), folder(&out, "{index:2}.{ext}"))
        };
        b.inputs = inputs.clone();
        let mut r = b.run(&RunOptions { threads, in_flight, ..RunOptions::default() });
        let files: Vec<Vec<u8>> = listing(&out).iter().map(|f| std::fs::read(out.join(f)).unwrap()).collect();
        for i in &mut r.items {
            for o in &mut i.outputs {
                o.path = None; // the folders differ
            }
        }
        reports.push((r, listing(&out), files));
    }
    assert_eq!(reports[0], reports[1]);
    assert_eq!(reports[0], reports[2]);
}

#[test]
fn cancelling_and_failing_leave_no_files() {
    let tmp = Tmp::new("cancel");
    let inputs = mixed_inputs(&tmp.join("in"));
    let out = tmp.join("out");
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let mut b = Batch::new(resize_sharpen(), folder(&out, "{stem}.{ext}"));
    b.inputs = inputs.clone();
    let o = RunOptions {
        cancel: Some(stop.clone()),
        on_item: Some(Arc::new(move |r: &ItemResult| {
            if r.index == 1 {
                s.store(true, Ordering::Relaxed);
            }
        })),
        ..one(1)
    };
    let r = b.run(&o);
    assert!(r.cancelled);
    assert_eq!(r.summary(), "7 items: 2 done, 5 not run (cancelled)");
    assert_eq!(listing(&out), ["0.png", "1.png"]);
    // Cancelled before starting: nothing at all.
    let r = b.run(&RunOptions { cancel: Some(stop), ..one(1) });
    assert_eq!(r.totals.not_run, 7);
    // A write that fails (a folder where the file should go) leaves no temporary file.
    let out2 = tmp.join("out2");
    std::fs::create_dir_all(out2.join("1.png")).unwrap();
    let mut b = Batch { existing: Existing::Replace, ..Batch::new(resize_sharpen(), folder(&out2, "{stem}.{ext}")) };
    b.inputs = inputs;
    let r = b.run(&one(1));
    assert_eq!(failed(&r.items[1]).message, format!("the output {} is a folder", out2.join("1.png").display()));
    assert_eq!(listing(&out2), ["0.png", "2.png", "4.png", "5.png", "g.gif"]);
}

#[test]
fn report_as_data() {
    let tmp = Tmp::new("data");
    let inputs = mixed_inputs(&tmp.join("in"));
    let mut b = Batch::new(Pipeline::new(), Output::Memory);
    b.inputs = inputs;
    let r = b.run(&one(1));
    let d = r.to_data();
    let root = d.node(d.root()).unwrap();
    let items = root.get("items").unwrap();
    assert_eq!(items.len(), 7);
    let i3 = items.at(3).unwrap();
    assert_eq!(i3.get("status").unwrap().as_str(), Some("failed"));
    assert!(i3.get("error").unwrap().as_str().is_some());
    let i6 = items.at(6).unwrap();
    assert_eq!(i6.get("format").unwrap().as_str(), Some("GIF"));
    let o = i6.get("outputs").unwrap().at(0).unwrap();
    assert_eq!(o.get("name").unwrap().as_str(), Some("g.gif"));
    assert_eq!(o.get("width").unwrap().as_i64(), Some(12));
    assert_eq!(root.get("totals").unwrap().get("done").unwrap().as_i64(), Some(6));
    assert!(root.get("error").unwrap().is_null());
}
