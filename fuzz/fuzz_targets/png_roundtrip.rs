#![no_main]
use brightkiln::imaging::png::{self, Compression, EncodeOptions, Filter, OutputDepth};
use brightkiln::imaging::{ConvertOptions, Depth, ErrorKind, Limits, Mode, PixelFormat, Raster};
use libfuzzer_sys::fuzz_target;

fn rgba(r: &Raster, depth: Depth) -> Vec<u8> {
    let f = PixelFormat::new(Mode::Rgba, depth).with_space(r.format().space);
    r.convert(f, &ConvertOptions::default()).unwrap().to_bytes()
}

fuzz_target!(|data: &[u8]| {
    // any file that decodes re-encodes and decodes to the same pixels
    let limits = Limits { max_pixels: 1 << 20, max_metadata: 1 << 20, ..Limits::default() };
    let opts = png::DecodeOptions { limits, ..png::DecodeOptions::default() };
    let Ok(d) = png::decode(data, &opts) else { return };
    let flags = data.last().copied().unwrap_or(0) as usize;
    let filters = [Filter::Adaptive, Filter::None, Filter::Sub, Filter::Up, Filter::Average, Filter::Paeth];
    let o = EncodeOptions {
        reduce: flags & 1 == 0,
        interlace: flags & 2 == 2,
        depth: if flags & 4 == 4 { OutputDepth::Sixteen } else { OutputDepth::Auto },
        filter: filters[(flags >> 3) % 6],
        compression: if flags & 128 == 128 { Compression::Fast } else { Compression::Default },
        idat_size: 1 + (flags as u32) * 37,
        ..EncodeOptions::default()
    };
    // metadata the decoder took but the encoder refuses (a key with a control character, say) is an option error
    let file = match png::encode_with(&d.raster, &d.meta, &o) {
        Ok(f) => f,
        Err(e) => {
            assert_eq!(e.kind, ErrorKind::Invalid);
            png::encode(&d.raster, &o).unwrap()
        }
    };
    let back = png::decode(&file, &opts).unwrap();
    assert!(back.warnings.is_empty());
    assert_eq!(back.raster.format().space, d.raster.format().space);
    if d.raster.format().mode == Mode::Indexed && o.depth != OutputDepth::Sixteen {
        assert_eq!(rgba(&back.raster, Depth::U8), rgba(&d.raster, Depth::U8));
    } else {
        assert_eq!(rgba(&back.raster, Depth::U16), rgba(&d.raster, Depth::U16));
    }
    // once written, metadata is stable: writing what was read back reads back the same
    let again = png::encode_with(&back.raster, &back.meta, &o).unwrap();
    assert_eq!(png::decode(&again, &opts).unwrap().meta, back.meta);
});
