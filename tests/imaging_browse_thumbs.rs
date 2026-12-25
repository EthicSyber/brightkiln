//! The browser's thumbnails (0.34): made from embedded previews or decoded images, shrunk, made sRGB, kept in
//! memory and on disk, on worker threads. Every thumbnail is compared byte for byte with one built from public calls.

use brightkiln::imaging::browse::{
    bucket, thumbnail, thumbnail_of_bytes, DiskCache, Embedded, Priority, Stamp, ThumbOptions, ThumbProfile,
    ThumbSource, Thumbnail, Thumbnailer, ThumbnailerOptions,
};
use brightkiln::imaging::color::{Profile, Transform};
use brightkiln::imaging::doc::{Document, Layer, Preview, SaveOptions};
use brightkiln::imaging::{
    self, jpeg, Depth, EncodeOptions, Format, IccProfile, ImageMeta, ImagingError, OpenOptions, Orientation,
    PixelFormat, Raster, Runner,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_thumbs_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A picture with alpha and detail, from integer arithmetic.
fn picture(w: u32, h: u32, alpha: bool) -> Raster {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    let mut s: u32 = w.wrapping_mul(31) ^ h;
    for y in 0..h {
        for x in 0..w {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let n = (s >> 24) as u8 & 31;
            px.extend_from_slice(&[
                ((x * 255) / w.max(1)) as u8 ^ n,
                ((y * 255) / h.max(1)) as u8,
                (((x + y) * 7) % 256) as u8,
                if alpha { ((x * 3 + y) % 256) as u8 } else { 255 },
            ]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

/// The area average of 3b3's grid, written out again: premultiplied integer weights, rounded once.
fn shrink(r: &Raster, side: u32) -> Raster {
    let (sw, sh) = (r.width() as u64, r.height() as u64);
    let side = side as u64;
    if sw <= side && sh <= side {
        return r.clone();
    }
    let m = sw.max(sh);
    let w = ((sw * side + m / 2) / m).clamp(1, side);
    let h = ((sh * side + m / 2) / m).clamp(1, side);
    let px = r.to_bytes();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    // weight of source s in output o along an axis of n source pixels and k outputs: overlap of
    // [o * n, (o + 1) * n) with [s * k, (s + 1) * k)
    let wt = |o: u64, s: u64, n: u64, k: u64| ((o + 1) * n).min((s + 1) * k).saturating_sub((o * n).max(s * k));
    for oy in 0..h {
        for ox in 0..w {
            let mut acc = [0u64; 4];
            for sy in (oy * sh / h)..((oy + 1) * sh).div_ceil(h).min(sh) {
                for sx in (ox * sw / w)..((ox + 1) * sw).div_ceil(w).min(sw) {
                    let k = wt(ox, sx, sw, w) * wt(oy, sy, sh, h);
                    let p = &px[((sy * sw + sx) * 4) as usize..][..4];
                    let a = p[3] as u64 * k;
                    for (s, &v) in acc.iter_mut().zip(&p[..3]) {
                        *s += v as u64 * a;
                    }
                    acc[3] += a;
                }
            }
            for &s in &acc[..3] {
                out.push((s + acc[3] / 2).checked_div(acc[3]).map_or(0, |v| v.min(255) as u8));
            }
            out.push(((acc[3] + sw * sh / 2) / (sw * sh)).min(255) as u8);
        }
    }
    Raster::from_bytes(w as u32, h as u32, PixelFormat::RGBA8, &out).unwrap()
}

/// What a decoded picture's thumbnail must be: 8-bit RGBA, shrunk, then mapped from its profile to sRGB.
fn reference(r: &Raster, meta: &ImageMeta, b: u32) -> (Raster, ThumbProfile) {
    let small = shrink(&r.convert(PixelFormat::RGBA8, &Default::default()).unwrap(), b);
    match Profile::from_meta(meta) {
        Ok(None) => (small, ThumbProfile::Assumed),
        Err(_) => (small, ThumbProfile::Unsupported),
        Ok(Some(p)) => {
            let t = Transform::new(&p, &Profile::srgb()).unwrap();
            (t.apply(&small, &Runner::new(1)).unwrap(), ThumbProfile::Converted)
        }
    }
}

fn check(t: &Thumbnail, want: &(Raster, ThumbProfile), what: &str) {
    assert_eq!((t.raster.width(), t.raster.height()), (want.0.width(), want.0.height()), "{what}");
    assert!(t.raster.to_bytes() == want.0.to_bytes(), "{what}: pixels");
    assert_eq!(t.profile, want.1, "{what}");
    assert_eq!(t.raster.format(), PixelFormat::RGBA8, "{what}");
}

#[test]
fn decoded_images_match_the_reference() {
    let o = ThumbOptions::default();
    for (w, h) in [(37, 21), (700, 300), (90, 1300), (1500, 1100)] {
        let img = picture(w, h, true);
        let rgb = img.convert(PixelFormat::RGB8, &Default::default()).unwrap();
        for f in Format::all() {
            if !f.can_encode() || *f == Format::Psd {
                continue;
            }
            let src = if *f == Format::Jpeg || *f == Format::Pnm { &rgb } else { &img };
            let file = imaging::encode(src, &ImageMeta::default(), &EncodeOptions::for_format(*f).unwrap()).unwrap();
            for side in [64, 200, 512, 1000] {
                let b = bucket(side);
                let t = thumbnail_of_bytes(&file, side, &o).unwrap();
                let (r, meta) = if *f == Format::Jpeg {
                    let long = w.max(h);
                    let scale = [(jpeg::Scale::Eighth, 8), (jpeg::Scale::Quarter, 4), (jpeg::Scale::Half, 2)]
                        .into_iter()
                        .find(|(_, d)| long.div_ceil(*d) >= b)
                        .map_or(jpeg::Scale::Full, |s| s.0);
                    let d = jpeg::decode(&file, &jpeg::DecodeOptions { scale, ..Default::default() }).unwrap();
                    (d.raster, d.meta)
                } else {
                    let d = imaging::decode(&file, &OpenOptions::default()).unwrap();
                    (d.raster, d.meta)
                };
                check(&t, &reference(&r, &meta, b), &format!("{w}x{h} {} at {side}", f.name()));
                assert_eq!((t.size, t.source), (Some((w, h)), ThumbSource::Decoded));
                assert!(t.raster.width() <= b && t.raster.height() <= b);
            }
        }
    }
}

#[test]
fn profiles_and_orientation() {
    let img = picture(400, 260, false);
    let o = ThumbOptions::default();
    // a Display P3 picture becomes sRGB
    let p3 = ImageMeta { icc: Some(Profile::display_p3().to_meta()), ..Default::default() };
    let png = imaging::encode(&img, &p3, &EncodeOptions::for_format(Format::Png).unwrap()).unwrap();
    let t = thumbnail_of_bytes(&png, 128, &o).unwrap();
    let d = imaging::decode(&png, &OpenOptions::default()).unwrap();
    check(&t, &reference(&d.raster, &d.meta, 128), "P3");
    assert_eq!(t.profile, ThumbProfile::Converted);
    // a profile that cannot be applied leaves the values as stored
    let bad = ImageMeta { icc: Some(IccProfile { name: "x".into(), data: vec![7; 300] }), ..Default::default() };
    let png = imaging::encode(&img, &bad, &EncodeOptions::for_format(Format::Png).unwrap()).unwrap();
    let t = thumbnail_of_bytes(&png, 128, &o).unwrap();
    assert_eq!(t.profile, ThumbProfile::Unsupported);
    assert!(t.raster.to_bytes() == shrink(&img, 128).to_bytes());
    // turned by its EXIF orientation: the size shown is turned too
    let turned = ImageMeta { orientation: Orientation::Rotate90, ..Default::default() };
    for f in [Format::Jpeg, Format::Png, Format::Tiff, Format::WebP] {
        let src =
            if f == Format::Jpeg { img.convert(PixelFormat::RGB8, &Default::default()).unwrap() } else { img.clone() };
        let Ok(file) = imaging::encode(&src, &turned, &EncodeOptions::for_format(f).unwrap()) else { continue };
        let t = thumbnail_of_bytes(&file, 256, &o).unwrap();
        let d = imaging::decode(&file, &OpenOptions::default()).unwrap();
        if d.raster.height() == 400 {
            assert_eq!(t.size, Some((260, 400)), "{}", f.name());
            assert_eq!((t.raster.width(), t.raster.height()), (166, 256), "{}", f.name());
        }
    }
}

fn doc_of(w: u32, h: u32, depth: Depth) -> Document {
    let mut d = Document::new(w, h, depth).unwrap();
    d.push(Layer::pixels("p", picture(w, h, true))).unwrap();
    d
}

#[test]
fn documents_and_their_previews() {
    let o = ThumbOptions::default();
    let d = doc_of(900, 500, Depth::U16);
    let flat = d.flatten(&Default::default()).unwrap();
    // .bkimage: its 256-pixel preview at bucket 256 and below, the document drawn above
    let file = d.to_bkimage(&SaveOptions::default()).unwrap();
    let prev = brightkiln::imaging::doc::read_preview(&file, &OpenOptions::default()).unwrap().unwrap();
    for side in [100, 256] {
        let t = thumbnail_of_bytes(&file, side, &o).unwrap();
        assert_eq!((t.source, t.size), (ThumbSource::Embedded, Some((900, 500))));
        check(&t, &(shrink(&prev, bucket(side)), ThumbProfile::Assumed), "bkimage preview");
    }
    let t = thumbnail_of_bytes(&file, 300, &o).unwrap();
    assert_eq!(t.source, ThumbSource::Decoded);
    check(&t, &reference(&flat, d.meta(), 512), "bkimage drawn");
    let always = ThumbOptions { embedded: Embedded::Always, ..o };
    assert_eq!(thumbnail_of_bytes(&file, 1000, &always).unwrap().source, ThumbSource::Embedded);
    let never = ThumbOptions { embedded: Embedded::Never, ..o };
    assert_eq!(thumbnail_of_bytes(&file, 100, &never).unwrap().source, ThumbSource::Decoded);
    let no_flat = ThumbOptions { flatten_documents: false, ..o };
    assert!(thumbnail_of_bytes(&file, 300, &no_flat).is_err());
    // without a preview, drawn
    let bare = d.to_bkimage(&SaveOptions { preview: Preview::None, ..Default::default() }).unwrap();
    let t = thumbnail_of_bytes(&bare, 100, &o).unwrap();
    check(&t, &reference(&flat, d.meta(), 128), "bkimage without preview");

    // OpenRaster: its 256-pixel thumbnail, else its merged image
    let ora = d.to_ora(&Default::default()).unwrap().data;
    let t = thumbnail_of_bytes(&ora, 200, &o).unwrap();
    assert_eq!((t.source, t.size), (ThumbSource::Embedded, Some((900, 500))));
    let t = thumbnail_of_bytes(&ora, 600, &o).unwrap();
    assert_eq!(t.source, ThumbSource::Decoded);
    let z = brightkiln::compress::zip::ZipReader::from_bytes(&ora, &Default::default());
    let merged = z.unwrap().read_name("mergedimage.png").unwrap();
    let m = imaging::decode(&merged, &OpenOptions::default()).unwrap();
    check(&t, &reference(&m.raster, &m.meta, 1024), "ORA merged");
}

/// A PSD file with a thumbnail resource (1036, or 1033 with red and blue swapped) put in front of its others.
fn psd_with_thumb(psd: &[u8], jpg: &[u8], id: u16, w: u32, h: u32) -> Vec<u8> {
    let be32 = |b: &[u8], i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
    let mode = be32(psd, 26);
    let at = 30 + mode;
    let n = be32(psd, at);
    let mut data = Vec::new();
    for v in [1u32, w, h, (w * 24).div_ceil(32) * 4, 0, jpg.len() as u32] {
        data.extend_from_slice(&v.to_be_bytes());
    }
    data.extend_from_slice(&[0, 24, 0, 1]);
    data.extend_from_slice(jpg);
    let mut res = b"8BIM".to_vec();
    res.extend_from_slice(&id.to_be_bytes());
    res.extend_from_slice(&[0, 0]);
    res.extend_from_slice(&(data.len() as u32).to_be_bytes());
    res.extend_from_slice(&data);
    if !data.len().is_multiple_of(2) {
        res.push(0);
    }
    let mut out = psd[..at].to_vec();
    out.extend_from_slice(&((n + res.len()) as u32).to_be_bytes());
    out.extend_from_slice(&res);
    out.extend_from_slice(&psd[at + 4..]);
    out
}

#[test]
fn psd_and_exif_thumbnails() {
    let o = ThumbOptions::default();
    let d = doc_of(600, 300, Depth::U8);
    let psd = d.to_psd(&Default::default()).unwrap().data;
    let small = picture(256, 128, false).convert(PixelFormat::RGB8, &Default::default()).unwrap();
    let jpg =
        imaging::encode(&small, &ImageMeta::default(), &EncodeOptions::for_format(Format::Jpeg).unwrap()).unwrap();
    let dj = jpeg::decode(&jpg, &Default::default())
        .unwrap()
        .raster
        .convert(PixelFormat::RGBA8, &Default::default())
        .unwrap();
    for id in [1036u16, 1033] {
        let file = psd_with_thumb(&psd, &jpg, id, 256, 128);
        // the file still reads
        assert_eq!(imaging::decode(&file, &OpenOptions::default()).unwrap().raster.width(), 600);
        let t = thumbnail_of_bytes(&file, 200, &o).unwrap();
        assert_eq!((t.source, t.size), (ThumbSource::Embedded, Some((600, 300))));
        let mut want = dj.to_bytes();
        if id == 1033 {
            for p in want.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
        }
        let want = Raster::from_bytes(256, 128, PixelFormat::RGBA8, &want).unwrap();
        check(&t, &(want, ThumbProfile::Assumed), "PSD resource");
        // too small for 512: the flattened image
        let t = thumbnail_of_bytes(&file, 400, &o).unwrap();
        assert_eq!(t.source, ThumbSource::Decoded);
    }
    let t = thumbnail_of_bytes(&psd, 100, &o).unwrap();
    let flat = imaging::decode(&psd, &OpenOptions::default()).unwrap();
    check(&t, &reference(&flat.raster, &flat.meta, 128), "PSD flattened");

    // EXIF: a 160 x 120 thumbnail of a 1600 x 1200 photo turned a quarter
    let thumb = picture(160, 120, false).convert(PixelFormat::RGB8, &Default::default()).unwrap();
    let tj = imaging::encode(&thumb, &ImageMeta::default(), &EncodeOptions::for_format(Format::Jpeg).unwrap()).unwrap();
    let main = picture(1600, 1200, false).convert(PixelFormat::RGB8, &Default::default()).unwrap();
    for (tw, th, used) in [(160u32, 120u32, true), (120, 120, false)] {
        let tj = if used {
            tj.clone()
        } else {
            let sq = picture(tw, th, false).convert(PixelFormat::RGB8, &Default::default()).unwrap();
            imaging::encode(&sq, &ImageMeta::default(), &EncodeOptions::for_format(Format::Jpeg).unwrap()).unwrap()
        };
        let meta = ImageMeta { exif: Some(exif_with_thumbnail(&tj)), ..Default::default() };
        let file = imaging::encode(&main, &meta, &EncodeOptions::for_format(Format::Jpeg).unwrap()).unwrap();
        let t = thumbnail_of_bytes(&file, 100, &o).unwrap();
        assert_eq!(t.size, Some((1200, 1600)));
        if used {
            assert_eq!(t.source, ThumbSource::Embedded);
            let r = jpeg::decode(&tj, &Default::default()).unwrap().raster.orient(Orientation::Rotate90).unwrap();
            check(
                &t,
                &(shrink(&r.convert(PixelFormat::RGBA8, &Default::default()).unwrap(), 128), ThumbProfile::Assumed),
                "EXIF",
            );
            // 160 is too small for bucket 256
            assert_eq!(thumbnail_of_bytes(&file, 200, &o).unwrap().source, ThumbSource::Decoded);
        } else {
            assert_eq!(t.source, ThumbSource::Decoded, "a thumbnail of another shape is not used");
        }
    }
}

/// EXIF data turning the picture a quarter (orientation 6) with a JPEG thumbnail in IFD1.
fn exif_with_thumbnail(jpg: &[u8]) -> Vec<u8> {
    let mut e = b"II*\0\x08\0\0\0".to_vec();
    // IFD0 at 8: one entry, then IFD1's offset
    e.extend_from_slice(&[1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
    let ifd1 = 8 + 2 + 12 + 4;
    e.extend_from_slice(&(ifd1 as u32).to_le_bytes());
    // IFD1: offset and length of the JPEG, then no next IFD
    let data = ifd1 + 2 + 24 + 4;
    e.extend_from_slice(&[2, 0]);
    e.extend_from_slice(&[0x01, 0x02, 4, 0, 1, 0, 0, 0]);
    e.extend_from_slice(&(data as u32).to_le_bytes());
    e.extend_from_slice(&[0x02, 0x02, 4, 0, 1, 0, 0, 0]);
    e.extend_from_slice(&(jpg.len() as u32).to_le_bytes());
    e.extend_from_slice(&[0, 0, 0, 0]);
    e.extend_from_slice(jpg);
    e
}

#[test]
fn limits() {
    let img = picture(2000, 1000, false);
    let png = imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::for_format(Format::Png).unwrap()).unwrap();
    let o = ThumbOptions { max_pixels: 1_999_999, ..Default::default() };
    assert_eq!(thumbnail_of_bytes(&png, 100, &o).unwrap_err().kind, imaging::ErrorKind::Limit);
    let o = ThumbOptions { max_file_bytes: 100, ..Default::default() };
    assert_eq!(thumbnail_of_bytes(&png, 100, &o).unwrap_err().kind, imaging::ErrorKind::Limit);
    // a document's preview is still read past the file limit
    let d = doc_of(500, 500, Depth::U8);
    let file = d.to_bkimage(&SaveOptions::default()).unwrap();
    assert_eq!(thumbnail_of_bytes(&file, 100, &o).unwrap().source, ThumbSource::Embedded);
    assert!(thumbnail_of_bytes(&file, 600, &o).is_err());
    assert!(thumbnail_of_bytes(b"", 100, &o).is_err());
    assert!(thumbnail_of_bytes(b"not a picture", 100, &o).is_err());
}

#[test]
fn damaged_files_never_panic() {
    let d = doc_of(300, 200, Depth::U8);
    let small = picture(256, 128, false).convert(PixelFormat::RGB8, &Default::default()).unwrap();
    let jpg =
        imaging::encode(&small, &ImageMeta::default(), &EncodeOptions::for_format(Format::Jpeg).unwrap()).unwrap();
    let files = vec![
        d.to_bkimage(&SaveOptions::default()).unwrap(),
        d.to_ora(&Default::default()).unwrap().data,
        psd_with_thumb(&d.to_psd(&Default::default()).unwrap().data, &jpg, 1036, 256, 128),
        imaging::encode(
            &small,
            &ImageMeta { exif: Some(exif_with_thumbnail(&jpg)), ..Default::default() },
            &EncodeOptions::for_format(Format::Jpeg).unwrap(),
        )
        .unwrap(),
    ];
    let o = ThumbOptions { embedded: Embedded::Always, ..Default::default() };
    let mut s: u32 = 5;
    for f in &files {
        for cut in [1, 9, 30, 100, f.len() / 3, f.len() - 1] {
            let _ = thumbnail_of_bytes(&f[..cut], 100, &o);
        }
        for _ in 0..40 {
            let mut b = f.clone();
            for _ in 0..4 {
                s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let at = (s >> 8) as usize % b.len().min(2048);
                b[at] ^= (s >> 3) as u8 | 1;
            }
            if let Ok(t) = thumbnail_of_bytes(&b, 100, &o) {
                assert!(t.raster.width() <= 128 && t.raster.height() <= 128);
            }
        }
    }
}

fn set_time(p: &Path, t: SystemTime) {
    std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

#[test]
fn disk_cache() {
    let dir = temp("disk");
    let c = DiskCache::new(dir.join("cache"), 1 << 20).unwrap();
    let pic = dir.join("pic.png");
    std::fs::write(&pic, b"x").unwrap();
    let st = Stamp::read(&pic).unwrap();
    let t = shrink(&picture(300, 200, true), 128);
    assert!(c.get(&pic, st, 128).is_none());
    c.put(&pic, st, 128, &t).unwrap();
    assert!(c.get(&pic, st, 128).unwrap().to_bytes() == t.to_bytes());
    assert!(c.get(&pic, st, 256).is_none());
    assert!(c.get(&pic, Stamp { size: 2, ..st }, 128).is_none());
    let later = Stamp { modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(5)), ..st };
    assert!(c.get(&pic, later, 128).is_none());
    assert!(c.get(&dir.join("other.png"), st, 128).is_none());
    assert_eq!(c.usage().0, 1);
    // the file's name and its keys
    let f = c.file_for(&pic, 128);
    let name = f.file_name().unwrap().to_str().unwrap().to_string();
    assert_eq!(name.len(), 36);
    let d = imaging::decode(&std::fs::read(&f).unwrap(), &OpenOptions::default()).unwrap();
    // (with `/` on Windows too, so that a cache's keys are the same on every system)
    let key = pic.to_str().unwrap().replace(std::path::MAIN_SEPARATOR, "/");
    assert_eq!(d.meta.text_value("bk:path"), Some(key.as_str()));
    assert_eq!(d.meta.text_value("bk:bucket"), Some("128"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(c.dir()).unwrap().permissions().mode() & 0o777, 0o700);
    }
    // damaged: not given, and replaced by the next put
    let mut b = std::fs::read(&f).unwrap();
    let n = b.len();
    b[n - 20] ^= 0xFF;
    std::fs::write(&f, &b).unwrap();
    assert!(c.get(&pic, st, 128).is_none());
    c.put(&pic, st, 128, &t).unwrap();
    assert!(c.get(&pic, st, 128).is_some());
    // another rule version: not given
    let other = d
        .meta
        .text
        .iter()
        .map(|e| if e.key == "bk:version" { imaging::TextEntry::new("bk:version", "0") } else { e.clone() })
        .collect();
    let png = imaging::encode(
        &d.raster,
        &ImageMeta { text: other, ..Default::default() },
        &EncodeOptions::for_format(Format::Png).unwrap(),
    )
    .unwrap();
    std::fs::write(&f, png).unwrap();
    assert!(c.get(&pic, st, 128).is_none());
    assert!(c.put(&pic, st, 128, &picture(300, 2, true)).is_err()); // not within its bucket
    c.remove(&pic);
    assert_eq!(c.usage().0, 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn disk_cache_pruning() {
    let dir = temp("prune");
    let one = {
        let c = DiskCache::new(dir.join("c"), 1 << 30).unwrap();
        let p = dir.join("p0");
        std::fs::write(&p, b"x").unwrap();
        c.put(&p, Stamp::read(&p).unwrap(), 128, &picture(100, 100, true)).unwrap();
        c.usage().1
    };
    // ten entries, used in a known order; room for five
    let c = DiskCache::new(dir.join("c"), one * 5).unwrap();
    let mut files = Vec::new();
    for i in 0..10 {
        let p = dir.join(format!("p{i}"));
        std::fs::write(&p, b"x").unwrap();
        c.put(&p, Stamp::read(&p).unwrap(), 128, &picture(100, 100, true)).unwrap();
        let f = c.file_for(&p, 128);
        set_time(&f, SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + [3, 9, 1, 7, 5, 0, 8, 2, 6, 4][i]));
        files.push((p, f));
    }
    // one picture gone; a leftover temporary file, and a fresh one kept
    std::fs::remove_file(&files[6].0).unwrap();
    let tmp_old = c.dir().join(".x.png.1-1.tmp");
    std::fs::write(&tmp_old, b"t").unwrap();
    set_time(&tmp_old, SystemTime::now() - Duration::from_secs(7200));
    let tmp_new = c.dir().join(".y.png.1-2.tmp");
    std::fs::write(&tmp_new, b"t").unwrap();
    let r = c.prune();
    // 9 left over 5: cut to 4 (90% of five), oldest first: uses 0, 1, 2, 3, 4 (pictures 5, 2, 7, 0, 9) go
    assert_eq!((r.gone, r.temporary, r.old, r.files), (1, 1, 5, 4));
    let left: Vec<usize> = (0..10).filter(|&i| files[i].1.exists()).collect();
    assert_eq!(left, [1, 3, 4, 8]);
    assert!(tmp_new.exists() && !tmp_old.exists());
    assert_eq!(r.bytes, c.usage().1);
    // a hit marks the entry used now
    let st = Stamp::read(&files[1].0).unwrap();
    assert!(c.get(&files[1].0, st, 128).is_some());
    let used = std::fs::metadata(&files[1].1).unwrap().modified().unwrap();
    assert!(used > SystemTime::now() - Duration::from_secs(60));
    c.clear();
    assert_eq!(c.usage(), (0, 0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn odd_paths_in_the_disk_cache() {
    use std::os::unix::ffi::OsStrExt;
    let dir = temp("oddpath");
    let c = DiskCache::new(dir.join("c"), 1 << 30).unwrap();
    for name in [&b"caf\xe9.png"[..], "café ☕.png".as_bytes()] {
        let p = dir.join(std::ffi::OsStr::from_bytes(name));
        // some file systems refuse names that are not UTF-8 (a Mac's APFS)
        if std::fs::write(&p, b"x").is_err() {
            assert!(std::str::from_utf8(name).is_err(), "a UTF-8 name is refused");
            continue;
        }
        let st = Stamp::read(&p).unwrap();
        c.put(&p, st, 256, &picture(10, 10, true)).unwrap();
        assert!(c.get(&p, st, 256).is_some());
        assert_eq!(c.prune().gone, 0); // its picture is found again from its key
        std::fs::remove_file(&p).unwrap();
        assert_eq!(c.prune().gone, 1);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

fn answers(t: &Thumbnailer, n: usize) -> Vec<(u64, Result<Thumbnail, ImagingError>)> {
    let end = Instant::now() + Duration::from_secs(60);
    let mut out = Vec::new();
    while out.len() < n && Instant::now() < end {
        t.wait(Duration::from_millis(100));
        out.extend(t.poll());
    }
    out
}

#[test]
fn thumbnailer_caches() {
    let dir = temp("thumbnailer");
    let cache = dir.join("cache");
    let opts = ThumbnailerOptions { threads: 2, disk: Some(cache.clone()), disk_min_file: 1000, ..Default::default() };
    let mut paths = Vec::new();
    for i in 0..6u32 {
        let p = dir.join(format!("p{i}.png"));
        let img = picture(300 + i * 40, 200, i.is_multiple_of(2));
        imaging::save(&p, &img, &ImageMeta::default(), &EncodeOptions::for_format(Format::Png).unwrap()).unwrap();
        paths.push(p);
    }
    let tiny = dir.join("tiny.png");
    imaging::save(&tiny, &picture(4, 4, true), &ImageMeta::default(), &EncodeOptions::for_format(Format::Png).unwrap())
        .unwrap();
    let stamps: Vec<Stamp> = paths.iter().map(|p| Stamp::read(p).unwrap()).collect();
    let want: Vec<Thumbnail> = paths.iter().map(|p| thumbnail(p, 128, &Default::default()).unwrap()).collect();
    {
        let t = Thumbnailer::new(opts.clone()).unwrap();
        for (i, p) in paths.iter().enumerate() {
            t.request(i as u64, p, stamps[i], 100, Priority::Visible);
        }
        t.request(99, &tiny, Stamp::read(&tiny).unwrap(), 100, Priority::Later);
        let got = answers(&t, 7);
        assert_eq!(got.len(), 7);
        for (k, r) in got {
            let r = r.unwrap();
            assert_eq!(r.source, ThumbSource::Decoded);
            if k < 6 {
                assert_eq!(r, want[k as usize]);
            }
        }
        // memory: at once, without a thread
        t.request(3, &paths[3], stamps[3], 128, Priority::Visible);
        let got = t.poll();
        assert_eq!((got[0].0, got[0].1.as_ref().unwrap().source), (3, ThumbSource::Memory));
        assert_eq!(t.memory_usage().0, 7);
        assert_eq!(t.disk().unwrap().usage().0, 6); // not the tiny one
    }
    // a new thumbnailer finds them on disk, with what they say
    let t = Thumbnailer::new(opts.clone()).unwrap();
    t.request(0, &paths[0], stamps[0], 128, Priority::Visible);
    let got = answers(&t, 1);
    let r = got[0].1.as_ref().unwrap();
    assert_eq!(r.source, ThumbSource::Disk);
    assert_eq!((&r.raster, r.size, r.profile), (&want[0].raster, want[0].size, want[0].profile));
    // a picture written again is made again
    imaging::save(
        &paths[0],
        &picture(50, 50, true),
        &ImageMeta::default(),
        &EncodeOptions::for_format(Format::Png).unwrap(),
    )
    .unwrap();
    set_time(&paths[0], SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000));
    let st = Stamp::read(&paths[0]).unwrap();
    t.request(0, &paths[0], st, 128, Priority::Visible);
    let got = answers(&t, 1);
    let r = got[0].1.as_ref().unwrap();
    assert_eq!((r.source, r.size), (ThumbSource::Decoded, Some((50, 50))));
    // forget drops memory and disk
    t.forget(&paths[1]);
    t.request(1, &paths[1], stamps[1], 128, Priority::Visible);
    assert_eq!(answers(&t, 1)[0].1.as_ref().unwrap().source, ThumbSource::Decoded);
    // pictures inside the cache folder are not cached there
    let inside = cache.join("look.png");
    std::fs::copy(&paths[2], &inside).unwrap();
    let before = t.disk().unwrap().usage().0;
    t.request(7, &inside, Stamp::read(&inside).unwrap(), 128, Priority::Visible);
    assert!(answers(&t, 1)[0].1.is_ok());
    assert_eq!(t.disk().unwrap().usage().0, before);
    // a missing file is an error for its key
    t.request(8, dir.join("gone.png"), stamps[0], 128, Priority::Visible);
    assert_eq!(answers(&t, 1)[0].1.as_ref().unwrap_err().kind, imaging::ErrorKind::Io);
    drop(t);

    // a memory budget of two thumbnails keeps the two used last
    let one = want[0].raster.width() as usize * want[0].raster.height() as usize * 4;
    let small = ThumbnailerOptions { memory_bytes: one * 2 + 100, disk: None, threads: 1, ..Default::default() };
    let t = Thumbnailer::new(small).unwrap();
    for (i, p) in paths.iter().enumerate().skip(1).take(3) {
        t.request(i as u64, p, stamps[i], 128, Priority::Visible);
        answers(&t, 1);
    }
    assert!(t.memory_usage().0 <= 2);
    t.request(3, &paths[3], stamps[3], 128, Priority::Visible);
    assert_eq!(t.poll().len(), 1); // the last one: from memory
    t.cancel_all();
    std::fs::remove_dir_all(&dir).unwrap();
}
