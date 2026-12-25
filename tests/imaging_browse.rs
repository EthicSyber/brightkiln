//! The browser's folder model (0.34): listing, filters, sorting, keys, watching, file details on threads.

use brightkiln::imaging::browse::{
    file_info, info_of_bytes, Change, FileInfo, Filter, InfoOptions, Infos, ListOptions, Listing, Priority, Sort,
    SortKey, Watcher,
};
use brightkiln::imaging::doc::{self, DocFormat, Document, Layer};
use brightkiln::imaging::{
    self, AnimFrame, AnimatedRaster, Delay, Depth, EncodeOptions, Format, ImageMeta, OpenOptions, PixelFormat, Raster,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_browse_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn touch(dir: &Path, name: &str, bytes: usize) {
    std::fs::write(dir.join(name), vec![7u8; bytes]).unwrap();
}

fn names(l: &Listing) -> Vec<String> {
    l.entries().iter().map(|e| e.display_name()).collect()
}

fn set_time(p: &Path, secs: u64) {
    let f = std::fs::File::options().write(true).open(p).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
}

/// Makes an entry whose name starts with `.` hidden: on Windows that takes the attribute, the name alone does nothing.
#[cfg(not(windows))]
fn hide(_: &Path) {}

#[cfg(windows)]
fn hide(p: &Path) {
    use std::os::windows::fs::MetadataExt;
    std::process::Command::new("attrib").arg("+h").arg(p).status().unwrap();
    assert!(std::fs::metadata(p).unwrap().file_attributes() & 2 != 0, "{} is not hidden", p.display());
}

#[test]
fn filters_hidden_and_order() {
    let d = temp("filters");
    std::fs::create_dir_all(d.join("b folder")).unwrap();
    std::fs::create_dir_all(d.join("A folder")).unwrap();
    std::fs::create_dir_all(d.join(".hidden folder")).unwrap();
    for (n, size) in [
        ("img10.PNG", 30),
        ("img2.jpg", 10),
        ("img1.webp", 20),
        ("doc.bkimage", 40),
        ("art.ora", 5),
        ("old.psd", 1),
        ("big.psb", 2),
        ("notes.txt", 3),
        ("noext", 4),
        (".secret.png", 6),
    ] {
        touch(&d, n, size);
    }
    hide(&d.join(".hidden folder"));
    hide(&d.join(".secret.png"));
    let read = |o: &ListOptions| names(&Listing::read(&d, o).unwrap());
    let o = ListOptions::default();
    assert_eq!(
        read(&o),
        ["A folder", "b folder", "art.ora", "big.psb", "doc.bkimage", "img1.webp", "img2.jpg", "img10.PNG", "old.psd"]
    );
    let images = ListOptions { filter: Filter::Images, ..o.clone() };
    assert_eq!(read(&images), ["A folder", "b folder", "big.psb", "img1.webp", "img2.jpg", "img10.PNG", "old.psd"]);
    let docs = ListOptions { filter: Filter::Documents, ..o.clone() };
    assert_eq!(read(&docs), ["A folder", "b folder", "art.ora", "big.psb", "doc.bkimage", "old.psd"]);
    let pngs = ListOptions { filter: Filter::Formats(vec![Format::Png, Format::Jpeg]), ..o.clone() };
    assert_eq!(read(&pngs), ["A folder", "b folder", "img2.jpg", "img10.PNG"]);
    let all = ListOptions { filter: Filter::All, hidden: true, ..o.clone() };
    assert_eq!(read(&all).len(), 13);
    assert_eq!(read(&all)[0], ".hidden folder");
    let hidden = ListOptions { hidden: true, ..o.clone() };
    assert!(read(&hidden).contains(&".secret.png".to_string()));

    // sorts: size, kind, date, by direction, folders mixed in
    let mut l = Listing::read(&d, &o).unwrap();
    let keys: Vec<u64> = l.entries().iter().map(|e| e.key).collect();
    l.set_sort(SortKey::Size.ascending(), |_| None);
    assert_eq!(
        names(&l),
        ["A folder", "b folder", "old.psd", "big.psb", "art.ora", "img2.jpg", "img1.webp", "img10.PNG", "doc.bkimage"]
    );
    l.set_sort(Sort { folders_first: false, ..SortKey::Size.descending() }, |_| None);
    assert_eq!(names(&l)[..2], ["doc.bkimage", "img10.PNG"]);
    assert_eq!(names(&l)[7..], ["A folder", "b folder"]); // folders are 0 bytes; equal sizes by name
    l.set_sort(SortKey::Kind.ascending(), |_| None);
    assert_eq!(names(&l)[2..], ["doc.bkimage", "img2.jpg", "art.ora", "img10.PNG", "big.psb", "old.psd", "img1.webp"]);
    for e in std::fs::read_dir(&d).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            set_time(&p, 500_000);
        }
    }
    for (i, n) in ["img2.jpg", "img1.webp", "img10.PNG"].iter().enumerate() {
        set_time(&d.join(n), 1_000_000 + i as u64);
    }
    let mut l = Listing::read(&d, &o).unwrap();
    l.set_sort(SortKey::Modified.descending(), |_| None);
    assert_eq!(names(&l)[2..5], ["img10.PNG", "img1.webp", "img2.jpg"]);
    // keys are the same for the same names in every listing and order
    let mut again: Vec<u64> = l.entries().iter().map(|e| e.key).collect();
    let mut first = keys.clone();
    again.sort_unstable();
    first.sort_unstable();
    assert_eq!(again, first);
    for e in l.entries() {
        assert_eq!(l.entry(e.key).unwrap().name, e.name);
        assert_eq!(l.key_of(&e.name), Some(e.key));
        assert_eq!(l.path_of(e.key).unwrap(), d.join(&e.name));
    }

    // dimensions: unknown last in both directions
    let dims = |names: &[(&str, (u32, u32))], l: &Listing| {
        let m: Vec<(u64, (u32, u32))> =
            names.iter().map(|(n, s)| (l.key_of(std::ffi::OsStr::new(n)).unwrap(), *s)).collect();
        move |k: u64| m.iter().find(|x| x.0 == k).map(|x| x.1)
    };
    let f = dims(&[("img2.jpg", (10, 10)), ("old.psd", (5, 30)), ("img1.webp", (200, 1))], &l);
    l.set_sort(SortKey::Dimensions.ascending(), &f);
    assert_eq!(names(&l)[2..5], ["img2.jpg", "old.psd", "img1.webp"]);
    l.set_sort(SortKey::Dimensions.descending(), &f);
    assert_eq!(names(&l)[2..5], ["img1.webp", "old.psd", "img2.jpg"]);
    assert_eq!(names(&l)[5..], ["art.ora", "big.psb", "doc.bkimage", "img10.PNG"]);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn limits_links_and_odd_names() {
    let d = temp("odd");
    for i in 0..20 {
        touch(&d, &format!("f{i}.png"), 1);
    }
    let l = Listing::read(&d, &ListOptions { max_entries: 7, ..Default::default() }).unwrap();
    assert_eq!((l.len(), l.truncated()), (7, true));
    let l = Listing::read(&d, &ListOptions { max_entries: 20, ..Default::default() }).unwrap();
    assert_eq!((l.len(), l.truncated()), (20, false));
    assert!(Listing::read(d.join("missing"), &ListOptions::default()).is_err());
    assert!(Listing::read(d.join("f1.png"), &ListOptions::default()).is_err());

    #[cfg(unix)]
    {
        use brightkiln::imaging::browse::EntryKind;
        use std::os::unix::ffi::OsStrExt;
        std::os::unix::fs::symlink(d.join("f1.png"), d.join("link.png")).unwrap();
        std::os::unix::fs::symlink(d.join("nothing"), d.join("broken.png")).unwrap();
        std::os::unix::fs::symlink(&d, d.join("loop")).unwrap();
        let bad = std::ffi::OsStr::from_bytes(b"caf\xe9.png");
        // some file systems refuse names that are not UTF-8 (a Mac's APFS: "Illegal byte sequence")
        let odd_ok = std::fs::write(d.join(bad), b"x").is_ok();
        let l = Listing::read(&d, &ListOptions { filter: Filter::All, ..Default::default() }).unwrap();
        let get = |n: &str| l.entries().iter().find(|e| e.display_name() == n).unwrap().clone();
        let link = get("link.png");
        assert_eq!((link.kind, link.link, link.size, link.error.is_none()), (EntryKind::File, true, 1, true));
        let broken = get("broken.png");
        assert_eq!((broken.kind, broken.link), (EntryKind::Other, true));
        assert!(broken.error.unwrap().contains("link to nothing"));
        assert_eq!(get("loop").kind, EntryKind::Folder); // a link to a folder is a folder (not followed further)
        if odd_ok {
            let odd = get("caf\u{fffd}.png");
            assert_eq!(odd.name, bad);
            assert_eq!(odd.extension().as_deref(), Some("png"));
        }
        // the default filter keeps the odd name (by extension) but not the broken link (not a file)
        let l = Listing::read(&d, &ListOptions::default()).unwrap();
        assert_eq!(names(&l).contains(&"caf\u{fffd}.png".to_string()), odd_ok);
        assert!(!names(&l).contains(&"broken.png".to_string()));
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn watching() {
    let d = temp("watch");
    touch(&d, "a.png", 1);
    touch(&d, "b.png", 1);
    let mut l = Listing::read(&d, &ListOptions::default()).unwrap();
    let (ka, kb) = (l.entries()[0].key, l.entries()[1].key);
    let w = Watcher::new(&l, Duration::ZERO);
    assert_eq!(w.path(), d.as_path());
    assert!(w.poll_now().is_empty());

    touch(&d, "c.png", 1);
    touch(&d, "a.png", 5); // changed size
    std::fs::remove_file(d.join("b.png")).unwrap();
    touch(&d, "skip.txt", 1); // filtered out: not a change
    let ch = w.poll_now();
    assert_eq!(ch.len(), 3);
    let applied = l.apply(&ch, |_| None);
    assert_eq!((applied.changed.clone(), applied.removed.clone()), (vec![ka], vec![kb]));
    assert_eq!(names(&l), ["a.png", "c.png"]);
    assert_eq!(l.entry(ka).unwrap().size, 5);
    let kc = applied.added[0];
    assert_eq!(l.entry(kc).unwrap().display_name(), "c.png");
    assert!(w.poll_now().is_empty() && w.poll().is_empty());

    // the folder goes away and comes back
    std::fs::remove_dir_all(&d).unwrap();
    let ch = w.poll_now();
    assert!(matches!(ch.last(), Some(Change::Failed(_))));
    let applied = l.apply(&ch, |_| None);
    assert_eq!(applied.removed.len(), 2);
    assert!(l.is_empty() && l.error().is_some());
    assert!(w.poll_now().is_empty()); // failing again is not news
    std::fs::create_dir_all(&d).unwrap();
    touch(&d, "c.png", 1);
    let ch = w.poll_now();
    assert_eq!(ch.len(), 2);
    assert_eq!(ch[0], Change::Readable);
    l.apply(&ch, |_| None);
    assert_eq!((names(&l), l.error()), (vec!["c.png".to_string()], None));
    assert_eq!(l.key_of(std::ffi::OsStr::new("c.png")), Some(kc)); // the same name gets its key again

    // too many entries
    let w2 = Watcher::new(
        &Listing::read(&d, &ListOptions { max_entries: 2, ..Default::default() }).unwrap(),
        Duration::ZERO,
    );
    touch(&d, "d.png", 1);
    touch(&d, "e.png", 1);
    assert!(w2.poll_now().contains(&Change::Truncated(true)));
    drop(w2);

    // on its own thread
    let w = Watcher::new(&l, Duration::from_millis(20));
    let end = Instant::now() + Duration::from_secs(20);
    let mut got = Vec::new();
    while got.len() < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        got.extend(w.poll());
    }
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().all(|c| matches!(c, Change::Added(_))));
    drop(w);
    std::fs::remove_dir_all(&d).unwrap();
}

/// EXIF data turning the picture a quarter turn (orientation 6).
fn exif6() -> Vec<u8> {
    let mut e = b"II*\0\x08\0\0\0\x01\0".to_vec();
    e.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
    e.extend_from_slice(&[0, 0, 0, 0]);
    e
}

fn noise(w: u32, h: u32) -> Raster {
    let mut s: u32 = 12345;
    let px: Vec<u8> = (0..w * h * 4)
        .map(|_| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (s >> 16) as u8
        })
        .collect();
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

/// One file of every kind: (name, bytes, the size shown).
fn files() -> Vec<(String, Vec<u8>, (u32, u32))> {
    let img = noise(37, 21);
    let rgb = img.convert(PixelFormat::RGB8, &Default::default()).unwrap();
    let turned = ImageMeta { exif: Some(exif6()), orientation: imaging::Orientation::Rotate90, ..Default::default() };
    let mut out = Vec::new();
    for f in Format::all() {
        if !f.can_encode() || *f == Format::Psd {
            continue;
        }
        let o = EncodeOptions::for_format(*f).unwrap();
        let src = if *f == Format::Jpeg || *f == Format::Pnm { &rgb } else { &img };
        for (tag, meta) in [("plain", ImageMeta::default()), ("turned", turned.clone())] {
            let Ok(bytes) = imaging::encode(src, &meta, &o) else { continue };
            let d = imaging::decode(&bytes, &OpenOptions::default()).unwrap();
            out.push((format!("{tag}.{}", f.extension()), bytes, (d.raster.width(), d.raster.height())));
        }
    }
    // an animation
    let mut anim = AnimatedRaster::new(37, 21);
    for _ in 0..3 {
        anim.frames.push(AnimFrame::new(img.clone(), Delay::from_ms(100)));
    }
    for f in [Format::Gif, Format::Png, Format::WebP] {
        let bytes = imaging::encode_animated(&anim, &EncodeOptions::for_format(f).unwrap()).unwrap();
        out.push((format!("anim.{}", f.extension()), bytes, (37, 21)));
    }
    // documents
    let mut d = Document::new(64, 48, Depth::U16).unwrap();
    d.push(Layer::pixels("noise", img)).unwrap();
    out.push(("doc.bkimage".into(), d.to_bkimage(&Default::default()).unwrap(), (64, 48)));
    out.push(("doc.ora".into(), d.to_ora(&Default::default()).unwrap().data, (64, 48)));
    out.push(("doc.psd".into(), d.to_psd(&Default::default()).unwrap().data, (64, 48)));
    out
}

#[test]
fn file_details_match_decoding() {
    let dir = temp("info");
    let mut turned = Vec::new();
    for (name, bytes, shown) in files() {
        let path = dir.join(&name);
        std::fs::write(&path, &bytes).unwrap();
        let i = file_info(&path, &InfoOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(i.size(), shown, "{name}");
        assert!(i.extension_matches, "{name}");
        let ext = name.rsplit('.').next();
        assert_eq!(info_of_bytes(&bytes, ext, &InfoOptions::default()).unwrap(), i, "{name}");
        // what loading gives
        if let Ok(l) = doc::load(&bytes, &Default::default()) {
            assert_eq!((l.document.width(), l.document.height()), shown, "{name}");
            let want = match l.format {
                DocFormat::Image(Format::Psd) => DocFormat::Psd,
                f => f,
            };
            assert_eq!(i.format, want, "{name}");
        }
        if name.starts_with("turned") && i.stored != i.size() {
            turned.push(name.clone());
        }
        if name.starts_with("anim") {
            assert!(i.animated, "{name}");
        }
        if name == "anim.gif" {
            assert_eq!(i.frames, Some(3));
        }
        // the wrong extension
        let i = info_of_bytes(&bytes, Some("qoi"), &InfoOptions::default()).unwrap();
        assert_eq!(i.extension_matches, name.ends_with(".qoi"), "{name}");
    }
    assert_eq!(turned, ["turned.png", "turned.jpg", "turned.tif", "turned.webp"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn details_past_the_head() {
    let dir = temp("head");
    let small = InfoOptions { head: 64, ..Default::default() };
    // a JPEG whose frame header comes after a long segment
    let meta = ImageMeta {
        jpeg_segments: vec![imaging::RawSegment { marker: 0xE5, data: vec![1; 5000] }],
        exif: Some(exif6()),
        ..Default::default()
    };
    let rgb = noise(40, 30).convert(PixelFormat::RGB8, &Default::default()).unwrap();
    let jpg = imaging::encode(&rgb, &meta, &EncodeOptions::for_format(Format::Jpeg).unwrap()).unwrap();
    std::fs::write(dir.join("long.jpg"), &jpg).unwrap();
    let i = file_info(dir.join("long.jpg"), &small).unwrap();
    assert_eq!(i.size(), (30, 40));
    // ... and not read whole when larger than `whole`
    let none = InfoOptions { whole: 100, ..small };
    assert!(file_info(dir.join("long.jpg"), &none).is_err());
    // a GIF's frames are counted to the end
    let mut anim = AnimatedRaster::new(9, 9);
    for _ in 0..40 {
        anim.frames.push(AnimFrame::new(noise(9, 9), Delay::from_ms(10)));
    }
    let gif = imaging::encode_animated(&anim, &EncodeOptions::for_format(Format::Gif).unwrap()).unwrap();
    std::fs::write(dir.join("many.gif"), &gif).unwrap();
    assert_eq!(file_info(dir.join("many.gif"), &small).unwrap().frames, Some(40));
    // an OpenRaster file is read by seeking, so its size is known from a small head
    let mut d = Document::new(300, 200, Depth::U8).unwrap();
    d.push(Layer::pixels("n", noise(300, 200))).unwrap();
    d.save_ora(dir.join("big.ora"), &Default::default()).unwrap();
    let tiny = InfoOptions { head: 4, whole: 0, ..Default::default() };
    assert_eq!(file_info(dir.join("big.ora"), &tiny).unwrap().size(), (300, 200));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn damaged_files_never_panic() {
    let mut seen_err = 0;
    for (name, bytes, _) in files() {
        for cut in [0, 1, 7, 8, 12, 20, 33, 64, bytes.len() / 2, bytes.len().saturating_sub(1)] {
            if info_of_bytes(&bytes[..cut.min(bytes.len())], None, &InfoOptions::default()).is_err() {
                seen_err += 1;
            }
        }
        let mut s: u32 = 99;
        for _ in 0..60 {
            let mut b = bytes.clone();
            for _ in 0..3 {
                s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let at = (s >> 8) as usize % b.len().min(512);
                b[at] ^= (s >> 3) as u8 | 1;
            }
            let _ = info_of_bytes(&b, None, &InfoOptions::default());
        }
        let _ = name;
    }
    assert!(seen_err > 0);
    assert!(info_of_bytes(b"", None, &InfoOptions::default()).is_err());
    assert!(info_of_bytes(b"PK\x03\x04 not a zip", None, &InfoOptions::default()).is_err());
}

#[test]
fn details_on_threads() {
    let dir = temp("infos");
    let all = files();
    for (name, bytes, _) in &all {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let infos = Infos::new(2, InfoOptions::default()).unwrap();
    assert_eq!(infos.live_threads(), 2);
    for (k, (name, _, _)) in all.iter().enumerate() {
        infos.request(k as u64, dir.join(name), if k.is_multiple_of(2) { Priority::Visible } else { Priority::Later });
    }
    infos.request(999, dir.join("missing.png"), Priority::Soon);
    let mut got: Vec<(u64, Result<FileInfo, imaging::ImagingError>)> = Vec::new();
    let end = Instant::now() + Duration::from_secs(60);
    while got.len() < all.len() + 1 && Instant::now() < end {
        infos.wait(Duration::from_millis(200));
        got.extend(infos.poll());
    }
    assert_eq!(got.len(), all.len() + 1);
    for (k, r) in &got {
        if *k == 999 {
            assert_eq!(r.as_ref().unwrap_err().kind, imaging::ErrorKind::Io);
        } else {
            assert_eq!(r.as_ref().unwrap().size(), all[*k as usize].2);
        }
    }
    assert_eq!(infos.pending(), 0);
    infos.request(1, dir.join(&all[1].0), Priority::Visible);
    infos.cancel_all();
    assert!(!infos.wait(Duration::from_millis(200)) || infos.poll().is_empty());
    drop(infos);
    std::fs::remove_dir_all(&dir).unwrap();
}
