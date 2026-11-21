//! Writes brightkiln's JPEG files for python/tests/test_encode_reference.py to compare with Pillow (libjpeg-turbo):
//! every PNG in IN_DIR is encoded with fixed settings, and each file and our own decoding of it are written to
//! OUT_DIR. Usage: `cargo run --example encode_reference -- IN_DIR OUT_DIR` (writes OUT_DIR/cases.json: per case the
//! source, the setting's name and options, the JPEG file and our decoded samples as raw bytes).

use brightkiln::imaging::jpeg::{self, CmykOutput, EncodeOptions, JpegColor, Subsampling};
use brightkiln::imaging::{self, ImageMeta, OpenOptions};
use std::fmt::Write as _;

/// (name, quality, subsampling as Pillow numbers it, progressive, colour)
const SETTINGS: &[(&str, u8, u8, bool, &str)] = &[
    ("q50", 50, 2, false, "ycbcr"),
    ("q75", 75, 2, false, "ycbcr"),
    ("q90", 90, 2, false, "ycbcr"),
    ("q75_444", 75, 0, false, "ycbcr"),
    ("q75_422", 75, 1, false, "ycbcr"),
    ("q75_prog", 75, 2, true, "ycbcr"),
    ("q90_prog_444", 90, 0, true, "ycbcr"),
    ("q85_grey", 85, 0, false, "grey"),
    ("q90_cmyk", 90, 0, false, "cmyk"),
    ("q90_ycck", 90, 0, false, "ycck"),
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (input, out) = (std::path::Path::new(&args[1]), std::path::Path::new(&args[2]));
    let mut names: Vec<_> = std::fs::read_dir(input)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    names.sort();
    let mut json = String::from("[\n");
    for path in &names {
        let src = imaging::open(path, &OpenOptions::default()).unwrap().raster;
        let stem = path.file_stem().unwrap().to_str().unwrap();
        for &(name, quality, sub, progressive, color) in SETTINGS {
            let o = EncodeOptions {
                quality,
                subsampling: [Subsampling::S444, Subsampling::S422, Subsampling::S420][sub as usize],
                progressive,
                color: match color {
                    "grey" => Some(JpegColor::Grey),
                    "cmyk" => Some(JpegColor::Cmyk),
                    "ycck" => Some(JpegColor::Ycck),
                    _ => None,
                },
                ..EncodeOptions::default()
            };
            let file = jpeg::encode(&src, &ImageMeta::default(), &o).unwrap();
            let d = jpeg::decode(&file, &jpeg::DecodeOptions { cmyk: CmykOutput::Keep, ..Default::default() }).unwrap();
            let base = format!("{stem}__{name}");
            std::fs::write(out.join(format!("{base}.jpg")), &file).unwrap();
            std::fs::write(out.join(format!("{base}.raw")), d.raster.to_bytes()).unwrap();
            if json.len() > 2 {
                json.push_str(",\n");
            }
            let _ = write!(
                json,
                "  {{\"source\": \"{stem}.png\", \"setting\": \"{name}\", \"quality\": {quality}, \"subsampling\": {sub}, \
                 \"progressive\": {progressive}, \"color\": \"{color}\", \"jpeg\": \"{base}.jpg\", \"raw\": \"{base}.raw\", \
                 \"width\": {}, \"height\": {}, \"channels\": {}}}",
                d.raster.width(),
                d.raster.height(),
                d.raster.format().bytes_per_pixel()
            );
        }
    }
    json.push_str("\n]\n");
    std::fs::write(out.join("cases.json"), json).unwrap();
}
