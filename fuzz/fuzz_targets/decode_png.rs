#![no_main]
use brightkiln::imaging::{png, Limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits { max_pixels: 1 << 22, max_metadata: 1 << 22, ..Limits::default() };
    let flags = data.first().copied().unwrap_or(0);
    let opts = png::DecodeOptions {
        limits,
        allow_partial: flags & 1 == 1,
        strict: flags & 2 == 2,
        expand_palette: flags & 4 == 4,
        ..png::DecodeOptions::default()
    };
    let whole = png::decode(data, &opts);
    // the same file in pieces of any size gives the same result
    let size = 1 + data.last().copied().unwrap_or(0) as usize % 97;
    let mut d = png::PngDecoder::new(&opts);
    let mut fed = Ok(());
    for p in data.chunks(size) {
        fed = d.feed(p);
        if fed.is_err() {
            break;
        }
    }
    let pieces = fed.and_then(|_| d.finish());
    match (whole, pieces) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.raster, b.raster);
            assert_eq!(a.meta, b.meta);
            assert_eq!(a.warnings, b.warnings);
        }
        (Err(a), Err(b)) => assert_eq!(a, b),
        _ => panic!("whole and pieces disagree"),
    }
    // every frame: a valid animation, its default image the one decode gives (both unturned)
    let ao = png::DecodeOptions { apply_orientation: false, ..opts };
    let ao = png::DecodeOptions { limits: Limits { max_animation_bytes: 1 << 24, ..ao.limits }, ..ao };
    if let Ok(d) = png::decode_animated(data, &ao) {
        let a = &d.animation;
        a.validate().unwrap();
        if let Ok(s) = png::decode(data, &ao) {
            assert_eq!(a.still.as_ref().unwrap_or(&a.frames[0].raster), &s.raster);
        }
        if a.width as u64 * a.height as u64 * a.frames.len() as u64 <= 1 << 22 {
            for c in a.canvases(&Default::default()).unwrap() {
                c.unwrap();
            }
        }
    }
});
