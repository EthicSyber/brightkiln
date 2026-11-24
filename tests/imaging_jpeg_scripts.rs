//! Piece 4k3b: custom progressive scripts (`jpeg::EncodeOptions::scans`: every valid script decodes to the
//! sequential file's pixels, with either coding; every rule of the standard's G.1.1.1 is checked) and extended
//! XMP (long packets written as extended XMP and read back as `XML:com.adobe.xmp.extended`).

use brightkiln::imaging::jpeg::{self, Coding, EncodeOptions, Scan, ScanScript};
use brightkiln::imaging::{ConvertOptions, ErrorKind, ImageMeta, PixelFormat, Raster, TextEntry};

fn photo(f: PixelFormat, w: u32, h: u32, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(9);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let n = (s >> 27) as i32 - 16;
            for v in [(x * 255 / w) as i32 + n, (y * 255 / h) as i32 - n, ((x * y) % 256) as i32] {
                px.push(v.clamp(0, 255) as u8);
            }
        }
    }
    let r = Raster::from_bytes(w, h, PixelFormat::RGB8, &px).unwrap();
    if f == PixelFormat::RGB8 {
        r
    } else {
        r.convert(f, &ConvertOptions::default()).unwrap()
    }
}

fn sc(components: &[u8], start: u8, end: u8, high: u8, low: u8) -> Scan {
    Scan { components: components.iter().fold(0, |m, &c| m | (1 << c)), start, end, high, low }
}

fn dec(f: &[u8]) -> jpeg::Decoded {
    jpeg::decode(f, &jpeg::DecodeOptions { strict: true, ..jpeg::DecodeOptions::default() }).unwrap()
}

fn with(scans: Vec<Scan>) -> EncodeOptions {
    EncodeOptions { progressive: true, scans: Some(ScanScript::new(&scans).unwrap()), ..EncodeOptions::default() }
}

#[test]
fn valid_scripts_decode_as_the_sequential_file() {
    let m = ImageMeta::default();
    let rgb = photo(PixelFormat::RGB8, 57, 43, 1);
    let grey = photo(PixelFormat::GREY8, 57, 43, 2);
    let colour_scripts = [
        // DC of each component on its own, then each AC band whole
        vec![
            sc(&[0], 0, 0, 0, 0),
            sc(&[1], 0, 0, 0, 0),
            sc(&[2], 0, 0, 0, 0),
            sc(&[0], 1, 63, 0, 0),
            sc(&[1], 1, 63, 0, 0),
            sc(&[2], 1, 63, 0, 0),
        ],
        // libjpeg's script for colour files in another order, with deep successive approximation
        vec![
            sc(&[0, 1, 2], 0, 0, 0, 3),
            sc(&[0], 1, 2, 0, 4),
            sc(&[0], 3, 63, 0, 2),
            sc(&[1, 2], 0, 0, 3, 2),
            sc(&[0], 0, 0, 3, 2),
            sc(&[2], 1, 63, 0, 0),
            sc(&[1], 1, 63, 0, 0),
            sc(&[0], 1, 2, 4, 3),
            sc(&[0, 1, 2], 0, 0, 2, 1),
            sc(&[0], 1, 2, 3, 2),
            sc(&[0], 3, 63, 2, 1),
            sc(&[0, 1, 2], 0, 0, 1, 0),
            sc(&[0], 1, 2, 2, 1),
            sc(&[0], 1, 63, 1, 0),
        ],
        // the luma's first coefficients in bands of their own, as far as 32 scans allow
        std::iter::once(sc(&[0, 1, 2], 0, 0, 0, 0))
            .chain((1..=28u8).map(|k| sc(&[0], k, k, 0, 0)))
            .chain([sc(&[0], 29, 63, 0, 0), sc(&[1], 1, 63, 0, 0), sc(&[2], 1, 63, 0, 0)])
            .collect(),
    ];
    for (i, s) in colour_scripts.into_iter().enumerate() {
        for coding in [Coding::Huffman, Coding::Arithmetic] {
            let seq = dec(&jpeg::encode(&rgb, &m, &EncodeOptions { coding, ..EncodeOptions::default() }).unwrap());
            let o = EncodeOptions { coding, ..with(s.clone()) };
            let f = jpeg::encode(&rgb, &m, &o).unwrap();
            let d = dec(&f);
            assert_eq!(d.raster, seq.raster, "script {i} {coding:?}");
            // as many SOS markers as scans
            let n = f.windows(2).filter(|w| *w == [0xFF, 0xDA]).count();
            assert_eq!(n, s.len());
        }
    }
    // grey, 12-bit, with restarts
    let g = with(vec![sc(&[0], 0, 0, 0, 13), sc(&[0], 1, 63, 0, 13), sc(&[0], 0, 0, 13, 12)]);
    assert!(jpeg::encode(&grey, &m, &g).is_err(), "incomplete");
    let mut s = vec![sc(&[0], 0, 0, 0, 5)];
    s.push(sc(&[0], 1, 63, 0, 5));
    for b in (0..5).rev() {
        s.push(sc(&[0], 0, 0, b + 1, b));
        s.push(sc(&[0], 1, 63, b + 1, b));
    }
    for precision in [0, 12] {
        for restart in [jpeg::Restart::None, jpeg::Restart::Mcus(3)] {
            let o = EncodeOptions { precision, restart, ..with(s.clone()) };
            let seq = EncodeOptions { precision, restart, ..EncodeOptions::default() };
            assert_eq!(
                dec(&jpeg::encode(&grey, &m, &o).unwrap()).raster,
                dec(&jpeg::encode(&grey, &m, &seq).unwrap()).raster
            );
        }
    }
}

#[test]
fn invalid_scripts_name_the_scan() {
    let m = ImageMeta::default();
    let rgb = photo(PixelFormat::RGB8, 16, 16, 3);
    let full = |c: u8| vec![sc(&[c], 0, 0, 0, 0), sc(&[c], 1, 63, 0, 0)];
    let rest: Vec<Scan> = [1u8, 2].iter().flat_map(|&c| full(c)).collect();
    let cases: Vec<(Vec<Scan>, &str)> = vec![
        (vec![], "at least one scan"),
        ([vec![sc(&[], 0, 0, 0, 0)], rest.clone()].concat(), "scan 0: no components"),
        ([vec![sc(&[0, 3], 0, 0, 0, 0)], rest.clone()].concat(), "component 3 is not in the frame"),
        ([vec![sc(&[0], 0, 5, 0, 0)], rest.clone()].concat(), "the band 0 to 5"),
        ([vec![sc(&[0], 3, 2, 0, 0)], rest.clone()].concat(), "the band 3 to 2"),
        ([vec![sc(&[0], 0, 0, 0, 0), sc(&[0, 1], 1, 63, 0, 0)], rest.clone()].concat(), "one component"),
        ([vec![sc(&[0], 1, 63, 0, 0), sc(&[0], 0, 0, 0, 0)], rest.clone()].concat(), "before its first DC scan"),
        ([vec![sc(&[0], 0, 0, 0, 14)], rest.clone()].concat(), "13 at most"),
        ([vec![sc(&[0], 0, 0, 0, 2), sc(&[0], 0, 0, 2, 0)], rest.clone()].concat(), "low must be high - 1"),
        ([vec![sc(&[0], 0, 0, 0, 0), sc(&[0], 0, 0, 0, 0)], rest.clone()].concat(), "already sent"),
        ([vec![sc(&[0], 0, 0, 0, 1), sc(&[0], 0, 0, 3, 2)], rest.clone()].concat(), "refines bit 2"),
        ([vec![sc(&[0], 0, 0, 0, 0), sc(&[0], 1, 30, 0, 0)], rest.clone()].concat(), "coefficient 31 is not sent"),
        ([vec![sc(&[0], 0, 0, 0, 1), sc(&[0], 1, 63, 0, 0)], rest.clone()].concat(), "coefficient 0 is not sent"),
    ];
    for (s, want) in cases {
        let e = jpeg::encode(&rgb, &m, &with(s.clone())).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        assert!(e.message.contains(want), "{} / {want} / {s:?}", e.message);
    }
    // more than ten blocks in a DC MCU: 4:2:0 luma is four, so three components of 4:4:4 are fine, but not CMYK
    // at 4 x 1 ... only YCbCr subsamples, so make one with 4:1:1 luma (four blocks) and check the count is right
    let o = EncodeOptions {
        subsampling: jpeg::Subsampling::S411,
        ..with([vec![sc(&[0, 1, 2], 0, 0, 0, 0)], (0..3).map(|c| sc(&[c], 1, 63, 0, 0)).collect()].concat())
    };
    assert!(jpeg::encode(&rgb, &m, &o).is_ok());
    // more than 32 scans
    let many: Vec<Scan> = (0..33).map(|_| sc(&[0], 0, 0, 0, 0)).collect();
    assert_eq!(ScanScript::new(&many).unwrap_err().kind, ErrorKind::Invalid);
    // a script without progressive, or with a lossless file
    let mut o = with(full(0));
    o.progressive = false;
    assert_eq!(jpeg::encode(&rgb, &m, &o).unwrap_err().kind, ErrorKind::Invalid);
    let o = EncodeOptions { lossless: Some(jpeg::Lossless::default()), progressive: false, ..with(full(0)) };
    assert_eq!(jpeg::encode(&rgb, &m, &o).unwrap_err().kind, ErrorKind::Invalid);
}

/// An XMP packet of about `n` bytes.
fn long_xmp(n: usize) -> String {
    let mut body = String::new();
    let mut i = 0;
    while body.len() < n {
        body.push_str(&format!("<rdf:li>keyword number {i} with some text é</rdf:li>"));
        i += 1;
    }
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:subject><rdf:Bag>{body}</rdf:Bag></dc:subject>\
         </rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
    )
}

fn text<'a>(m: &'a ImageMeta, key: &str) -> Option<&'a str> {
    m.text.iter().find(|t| t.key == key).map(|t| t.value.as_str())
}

#[test]
fn extended_xmp_round_trips() {
    let r = photo(PixelFormat::RGB8, 16, 16, 4);
    for n in [65_505, 70_000, 200_000, 400_000] {
        let x = long_xmp(n);
        let mut meta = ImageMeta::default();
        meta.text.push(TextEntry::new("XML:com.adobe.xmp", &x));
        let f = jpeg::encode(&r, &meta, &EncodeOptions::default()).unwrap();
        let d = dec(&f);
        assert!(d.meta.jpeg_segments.is_empty(), "{:?}", d.meta.jpeg_segments.len());
        let main = text(&d.meta, "XML:com.adobe.xmp").unwrap();
        let ext = text(&d.meta, "XML:com.adobe.xmp.extended").unwrap();
        assert!(main.contains("xmpNote:HasExtendedXMP=\"") && main.len() < 1000);
        // the extended part is the packet without its wrapper
        assert!(ext.starts_with("<x:xmpmeta") && ext.ends_with("</x:xmpmeta>"));
        assert!(x.contains(ext));
        // written again, the same segments
        let again = jpeg::encode(&r, &d.meta, &EncodeOptions::default()).unwrap();
        assert_eq!(again, f);
        // without XMP
        let none = jpeg::encode(&r, &meta, &EncodeOptions { write_xmp: false, ..EncodeOptions::default() }).unwrap();
        assert!(text(&dec(&none).meta, "XML:com.adobe.xmp").is_none());
    }
    // a packet that fits stays one segment, as before
    let mut meta = ImageMeta::default();
    meta.text.push(TextEntry::new("XML:com.adobe.xmp", long_xmp(60_000)));
    let d = dec(&jpeg::encode(&r, &meta, &EncodeOptions::default()).unwrap());
    assert!(text(&d.meta, "XML:com.adobe.xmp.extended").is_none());
    assert_eq!(text(&d.meta, "XML:com.adobe.xmp"), text(&meta, "XML:com.adobe.xmp"));
}

#[test]
fn extended_xmp_entries_and_their_guid() {
    let r = photo(PixelFormat::RGB8, 16, 16, 5);
    let ext = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF/></x:xmpmeta>".repeat(3000);
    // a main packet whose GUID is stale gets the extended data's MD5
    let main = "<x:xmpmeta><rdf:Description xmpNote:HasExtendedXMP=\"00000000000000000000000000000000\"/></x:xmpmeta>";
    let mut meta = ImageMeta::default();
    meta.text.push(TextEntry::new("XML:com.adobe.xmp", main));
    meta.text.push(TextEntry::new("XML:com.adobe.xmp.extended", &ext));
    let d = dec(&jpeg::encode(&r, &meta, &EncodeOptions::default()).unwrap());
    let got = text(&d.meta, "XML:com.adobe.xmp").unwrap();
    assert!(!got.contains("00000000000000000000000000000000") && got.len() == main.len());
    assert_eq!(text(&d.meta, "XML:com.adobe.xmp.extended"), Some(ext.as_str()));
    // the element form of the note works too
    let el = "<x:xmpmeta><xmpNote:HasExtendedXMP>FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF</xmpNote:HasExtendedXMP></x:xmpmeta>";
    meta.text[0] = TextEntry::new("XML:com.adobe.xmp", el);
    let d = dec(&jpeg::encode(&r, &meta, &EncodeOptions::default()).unwrap());
    assert_eq!(text(&d.meta, "XML:com.adobe.xmp.extended"), Some(ext.as_str()));
    // no main packet: a minimal one
    let only = ImageMeta { text: vec![TextEntry::new("XML:com.adobe.xmp.extended", &ext)], ..ImageMeta::default() };
    let d = dec(&jpeg::encode(&r, &only, &EncodeOptions::default()).unwrap());
    assert!(text(&d.meta, "XML:com.adobe.xmp").unwrap().contains("HasExtendedXMP"));
    // a main packet without the note is an error
    meta.text[0] = TextEntry::new("XML:com.adobe.xmp", "<x:xmpmeta/>");
    let e = jpeg::encode(&r, &meta, &EncodeOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
}

#[test]
fn damaged_extended_xmp_stays_raw() {
    let r = photo(PixelFormat::RGB8, 16, 16, 6);
    let mut meta = ImageMeta::default();
    meta.text.push(TextEntry::new("XML:com.adobe.xmp", long_xmp(150_000)));
    let f = jpeg::encode(&r, &meta, &EncodeOptions::default()).unwrap();
    // one byte of the second chunk's data changed: the MD5 no longer matches
    let ext = b"http://ns.adobe.com/xmp/extension/\0";
    let starts: Vec<usize> = f.windows(ext.len()).enumerate().filter(|(_, w)| *w == ext).map(|(i, _)| i).collect();
    assert_eq!(starts.len(), 3);
    let mut bad = f.clone();
    bad[starts[1] + 100] ^= 1;
    let d = dec(&bad);
    assert!(text(&d.meta, "XML:com.adobe.xmp.extended").is_none());
    assert_eq!(d.meta.jpeg_segments.len(), 3);
    // a chunk missing: also kept raw
    let seg_len = |at: usize| u16::from_be_bytes([f[at - 2], f[at - 1]]) as usize;
    let mut cut = f[..starts[2] - 4].to_vec();
    cut.extend_from_slice(&f[starts[2] - 2 + seg_len(starts[2])..]);
    let d = dec(&cut);
    assert!(text(&d.meta, "XML:com.adobe.xmp.extended").is_none());
    assert_eq!(d.meta.jpeg_segments.len(), 2);
}
