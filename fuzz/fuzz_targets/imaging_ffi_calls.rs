#![no_main]
//! The imaging C API driven by bytes: each byte picks a call (make a raster from bytes, clone, free, apply a step,
//! blend, composite, histogram, quantize, convert, orient) on a small pool of handles, with arguments from the
//! next bytes. Nothing may panic, every call must give what the Rust call with the same arguments gives (the
//! same pixels, or the same error message), and the live handle counts must be back where they started.
use brightkiln::imaging::adjust::{self, HistogramOptions};
use brightkiln::imaging::batch::{LoadOptions, Pipeline, Sources, Step};
use brightkiln::imaging::composite::{self, BlendMode, Composite, PorterDuff};
use brightkiln::imaging::{
    self, ConvertOptions, Depth, ImageMeta, Mode, Orientation, PixelFormat, QuantizeOptions, Raster,
};
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Arc;

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }
    fn get(&mut self) -> u8 {
        self.byte().unwrap_or(0)
    }
}

const FORMATS: [PixelFormat; 8] = [
    PixelFormat::GREY8,
    PixelFormat::GREY16,
    PixelFormat::RGB8,
    PixelFormat::RGBA8,
    PixelFormat::RGBA16,
    PixelFormat::RGBA_F32,
    PixelFormat { mode: Mode::GreyAlpha, depth: Depth::U8, space: imaging::ColorSpace::Srgb },
    PixelFormat { mode: Mode::Cmyk, depth: Depth::U8, space: imaging::ColorSpace::Srgb },
];

/// Step texts; `#` becomes a number from the input.
const STEPS: &[&str] = &[
    r#"{"gaussian_blur": {"sigma_x": #}}"#,
    r#"{"box_blur": {"radius_x": #}}"#,
    r#"{"median": {"radius": #}}"#,
    r#"{"resize": {"exact": [#, #]}}"#,
    r#"{"resize_by": {"sx": 0.#, "sy": 1.#}}"#,
    r#"{"crop_subpixel": {"x": 0.#, "y": -#, "width": #, "height": #}}"#,
    r#"{"transform": {"moves": [{"rotate": #}, {"scale": [1.#, 0.#]}], "sampler": "bilinear"}}"#,
    r#"{"rotate": {"degrees": #, "frame": "same"}}"#,
    r#"{"crop": {"rect": [#, #, #, #]}}"#,
    r#"{"pad": {"left": #, "bottom": #, "edge": "wrap"}}"#,
    r#"{"levels": {"master": {"in_black": 0.#, "gamma": 1.#}}}"#,
    r#"{"posterize": {"levels": #}}"#,
    r#"{"quantize": {"colors": #}}"#,
    r#"{"convert": {"format": {"mode": "indexed", "depth": "u8"}, "palette": [[0, 0, 0, 255], [#, #, #, 255]], "dither": {"diffusion": {"kernel": "atkinson", "serpentine": true}}}}"#,
    r#"{"alpha_to_grey": {}}"#,
    r#"{"alpha_from_grey": {"grey": "p"}}"#,
    r#"{"overlay": {"image": "p", "anchor": "centre", "opacity": 0.#}}"#,
    r#"{"equalize": {}}"#,
    r#"{"auto_levels": {"clip": 0.0#}}"#,
    r#"{"hsl": {"hue": #, "saturation": 1.#}}"#,
    r#"{"threshold": {"level": 0.#}}"#,
    r#"{"add_noise": {"seed": #}}"#,
    r#"{"meta": "strip_all"}"#,
];

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn message() -> String {
    let mut buf = vec![0u8; 4096];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn c_fmt(f: PixelFormat) -> BkImgPixelFormat {
    let mode = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk]
        .iter()
        .position(|m| *m == f.mode)
        .unwrap() as u32;
    let depth = [Depth::U8, Depth::U16, Depth::F32].iter().position(|d| *d == f.depth).unwrap() as u32;
    let space = if f.space == imaging::ColorSpace::Srgb { BK_IMG_SPACE_SRGB } else { BK_IMG_SPACE_LINEAR };
    BkImgPixelFormat { mode, depth, space }
}

/// The raster a handle holds, read back through C (its bytes, format and palette).
fn back(h: *const BkImgRaster) -> Raster {
    let (mut w, mut hh) = (0, 0);
    let mut f = BkImgPixelFormat { mode: 0, depth: 0, space: 0 };
    assert_eq!(unsafe { bk_img_raster_info(h, &mut w, &mut hh, &mut f) }, BK_OK);
    let fmt = PixelFormat {
        mode: [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk][f.mode as usize],
        depth: [Depth::U8, Depth::U16, Depth::F32][f.depth as usize],
        space: [imaging::ColorSpace::Srgb, imaging::ColorSpace::Linear][f.space as usize],
    };
    let mut size = 0u64;
    assert_eq!(unsafe { bk_img_raster_byte_size(h, &mut size) }, BK_OK);
    let mut b = vec![0u8; size as usize];
    assert_eq!(unsafe { bk_img_raster_read(h, null(), &f, b.as_mut_ptr(), b.len(), 0) }, BK_OK);
    let mut r = Raster::from_bytes(w, hh, fmt, &b).unwrap();
    let mut n = 0;
    assert_eq!(unsafe { bk_img_raster_palette(h, null_mut(), 0, &mut n) }, BK_OK);
    if n > 0 {
        let mut p = vec![0u8; n * 4];
        assert_eq!(unsafe { bk_img_raster_palette(h, p.as_mut_ptr(), n, &mut n) }, BK_OK);
        r.set_palette(p.as_chunks::<4>().0.to_vec()).unwrap();
    }
    r
}

struct Pool {
    c: Vec<*mut BkImgRaster>,
    r: Vec<Raster>,
}

impl Pool {
    /// Keeps a result (made by C, expected as `want`) if it is small, else frees it.
    fn keep(&mut self, h: *mut BkImgRaster, want: Raster) {
        assert_eq!(back(h), want);
        if self.c.len() < 8 && want.width() as u64 * want.height() as u64 <= 4096 {
            self.c.push(h);
            self.r.push(want);
        } else {
            assert_eq!(unsafe { bk_img_raster_free(h) }, BK_OK);
        }
    }
    fn pick(&self, b: &mut Bytes<'_>) -> Option<usize> {
        if self.c.is_empty() {
            None
        } else {
            Some(b.get() as usize % self.c.len())
        }
    }
}

/// A C result against the Rust one: the same raster, or the same error message.
fn check(code: i32, h: *mut BkImgRaster, want: Result<Raster, String>, pool: &mut Pool) {
    match want {
        Ok(w) => {
            assert_eq!(code, BK_OK, "{}", message());
            pool.keep(h, w);
        }
        Err(e) => {
            assert!(code < 0 && h.is_null());
            assert_eq!(message(), e);
        }
    }
}

fn step_text(t: &str, b: &mut Bytes<'_>) -> String {
    let mut out = String::new();
    for ch in t.chars() {
        if ch == '#' {
            out.push_str(&(b.get() % 40).to_string());
        } else {
            out.push(ch);
        }
    }
    out
}

fuzz_target!(|data: &[u8]| {
    let live = || {
        (
            bk_img_raster_live_handles(),
            bk_img_meta_live_handles(),
            bk_img_histogram_live_handles(),
            bk_img_sources_live_handles(),
        )
    };
    let start = live();
    let mut b = Bytes(data);
    let mut pool = Pool { c: Vec::new(), r: Vec::new() };
    let mut pic = Raster::new(4, 3, PixelFormat::RGBA8).unwrap();
    pic.fill([0.2, 0.9, 0.4, 0.6]);
    let mut csrc = null_mut();
    assert_eq!(unsafe { bk_img_sources_new(&mut csrc) }, BK_OK);
    let mut rsrc = Sources::default();
    {
        let f = c_fmt(pic.format());
        let bytes = pic.to_bytes();
        let mut h = null_mut();
        assert_eq!(unsafe { bk_img_raster_from_bytes(4, 3, &f, bytes.as_ptr(), bytes.len(), 0, &mut h) }, BK_OK);
        let (n, l) = s("p");
        assert_eq!(unsafe { bk_img_sources_add_image(csrc, n, l, h) }, BK_OK);
        assert_eq!(unsafe { bk_img_raster_free(h) }, BK_OK);
        rsrc.image("p", &pic);
    }
    let none = |p: &Path| -> std::io::Result<Vec<u8>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("no picture or data named \"{}\" was given (bk_img_sources_add_image)", p.display()),
        ))
    };
    let lo = LoadOptions { files: Some(Arc::new(none)), ..LoadOptions::default() };
    for _ in 0..24 {
        let Some(op) = b.byte() else { break };
        match op % 10 {
            0 => {
                let (w, h) = (b.get() as u32 % 17, b.get() as u32 % 17);
                let f = FORMATS[b.get() as usize % FORMATS.len()];
                let n = (w * h) as usize * f.bytes_per_pixel();
                let px: Vec<u8> =
                    (0..n).map(|i| data.get(i % data.len().max(1)).copied().unwrap_or(0) ^ i as u8).collect();
                let want = Raster::from_bytes(w, h, f, &px);
                let cf = c_fmt(f);
                let mut hd = null_mut();
                let code = unsafe { bk_img_raster_from_bytes(w, h, &cf, px.as_ptr(), px.len(), 0, &mut hd) };
                check(code, hd, want.map_err(|e| e.to_string()), &mut pool);
            }
            1 => {
                let Some(i) = pool.pick(&mut b) else { continue };
                let mut hd = null_mut();
                let code = unsafe { bk_img_raster_clone(pool.c[i], &mut hd) };
                let want = pool.r[i].clone();
                check(code, hd, Ok(want), &mut pool);
            }
            2 => {
                let Some(i) = pool.pick(&mut b) else { continue };
                assert_eq!(unsafe { bk_img_raster_free(pool.c.remove(i)) }, BK_OK);
                pool.r.remove(i);
            }
            3 => {
                let Some(i) = pool.pick(&mut b) else { continue };
                let t = step_text(STEPS[b.get() as usize % STEPS.len()], &mut b);
                let (p, n) = s(&t);
                let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
                let code = unsafe { bk_img_apply(pool.c[i], null(), p, n, csrc, null(), &mut out) };
                let want = match Step::from_text(&t, &lo, &mut rsrc.clone()) {
                    Err(e) => Err(e.to_string()),
                    Ok(st) => {
                        let name = st.name().to_string();
                        Pipeline::new()
                            .then(st)
                            .apply(&pool.r[i], &ImageMeta::default(), &Default::default())
                            .map(|a| a.raster)
                            .map_err(|e| {
                                let m = e.to_string();
                                m.strip_prefix(&format!("step 0 ({name}): ")).unwrap_or(&m).to_string()
                            })
                    }
                };
                if code == BK_OK {
                    assert_eq!(unsafe { bk_img_meta_free(out.meta) }, BK_OK);
                }
                check(code, out.raster, want, &mut pool);
            }
            4 => {
                let (Some(i), Some(j)) = (pool.pick(&mut b), pool.pick(&mut b)) else { continue };
                let modes = [
                    ("normal", BlendMode::Normal),
                    ("multiply", BlendMode::Multiply),
                    ("color_burn", BlendMode::ColorBurn),
                    ("saturation", BlendMode::Saturation),
                ];
                let (name, mode) = modes[b.get() as usize % modes.len()];
                let t = format!(r#"{{"mode": "{name}"}}"#);
                let (p, n) = s(&t);
                let mut hd = null_mut();
                let code = unsafe { bk_img_blend(pool.c[i], pool.c[j], p, n, null(), &mut hd) };
                let want =
                    composite::blend(&pool.r[i], &pool.r[j], mode, &Default::default()).map_err(|e| e.to_string());
                check(code, hd, want, &mut pool);
            }
            5 => {
                let (Some(i), Some(j)) = (pool.pick(&mut b), pool.pick(&mut b)) else { continue };
                let (x, y) = (b.get() as i8 as i32 / 8, b.get() as i8 as i32 / 8);
                let ops = [
                    ("over", PorterDuff::Over),
                    ("xor", PorterDuff::Xor),
                    ("destination_in", PorterDuff::DestinationIn),
                ];
                let (name, o) = ops[b.get() as usize % ops.len()];
                let t = format!(r#"{{"x": {x}, "y": {y}, "op": "{name}"}}"#);
                let (p, n) = s(&t);
                let mut hd = null_mut();
                let code = unsafe { bk_img_composite(pool.c[i], pool.c[j], p, n, null(), null(), &mut hd) };
                let c = Composite { x, y, op: o, ..Composite::default() };
                let want = composite::composite(&pool.r[i], &pool.r[j], &c).map_err(|e| e.to_string());
                check(code, hd, want, &mut pool);
            }
            6 => {
                let Some(i) = pool.pick(&mut b) else { continue };
                let bins = 1 + b.get() as usize % 64;
                let luma = b.get() & 1 == 1;
                let t = format!(r#"{{"bins": {bins}, "luma": {luma}}}"#);
                let (p, n) = s(&t);
                let mut h = null_mut();
                let code = unsafe { bk_img_histogram(pool.c[i], p, n, null(), &mut h) };
                let want = adjust::histogram(&pool.r[i], &HistogramOptions { bins, luma, ..Default::default() });
                match want {
                    Ok(w) => {
                        assert_eq!(code, BK_OK);
                        let mut info = BkImgHistogramInfo::default();
                        assert_eq!(unsafe { bk_img_histogram_info(h, &mut info) }, BK_OK);
                        assert_eq!((info.pixels, info.channels as usize), (w.pixels, w.channels.len()));
                        let mut v = vec![0u64; info.bins];
                        let mut cnt = 0;
                        assert_eq!(unsafe { bk_img_histogram_bins(h, 0, v.as_mut_ptr(), v.len(), &mut cnt) }, BK_OK);
                        assert_eq!(v, w.channels[0].bins);
                        assert_eq!(unsafe { bk_img_histogram_free(h) }, BK_OK);
                    }
                    Err(e) => assert_eq!(message(), e.to_string()),
                }
            }
            7 => {
                // One raster, or up to three together (one palette for all, as for an animation's frames).
                let many = 1 + b.get() as usize % 3;
                let mut picked = Vec::new();
                for _ in 0..many {
                    if let Some(i) = pool.pick(&mut b) {
                        picked.push(i);
                    }
                }
                if picked.is_empty() {
                    continue;
                }
                let colors = 1 + b.get() as u16;
                let refine = b.get() as u32 % 4;
                let t = format!(r#"{{"colors": {colors}, "refine": {refine}}}"#);
                let (p, n) = s(&t);
                let mut buf = [0u8; 1024];
                let mut count = 0;
                let hs: Vec<*const BkImgRaster> = picked.iter().map(|&i| pool.c[i] as *const BkImgRaster).collect();
                let code =
                    unsafe { bk_img_quantize(hs.as_ptr(), hs.len(), p, n, null(), buf.as_mut_ptr(), &mut count) };
                let q = QuantizeOptions { colors, refine, ..Default::default() };
                let rs: Vec<imaging::Raster> = picked.iter().map(|&i| pool.r[i].clone()).collect();
                let want = if rs.len() == 1 { imaging::quantize(&rs[0], &q) } else { imaging::quantize_all(&rs, &q) };
                match want {
                    Ok(w) => {
                        assert_eq!(code, BK_OK, "{}", message());
                        assert_eq!(buf[..count * 4].as_chunks::<4>().0.to_vec(), w);
                    }
                    Err(e) => assert_eq!(message(), e.to_string()),
                }
            }
            8 => {
                let Some(i) = pool.pick(&mut b) else { continue };
                let f = FORMATS[b.get() as usize % FORMATS.len()];
                let dithers = ["{}", r#"{"dither": {"ordered": {"size": 4}}}"#, r#"{"background": [1, 1, 1, 1]}"#];
                let t = dithers[b.get() as usize % dithers.len()];
                let (p, n) = s(t);
                let cf = c_fmt(f);
                let mut hd = null_mut();
                let code = unsafe { bk_img_raster_convert(pool.c[i], &cf, p, n, null(), &mut hd) };
                let want = pool.r[i].convert(f, &ConvertOptions::from_text(t).unwrap()).map_err(|e| e.to_string());
                check(code, hd, want, &mut pool);
            }
            _ => {
                let Some(i) = pool.pick(&mut b) else { continue };
                let e = b.get() as u32 % 10;
                let mut hd = null_mut();
                let code = unsafe { bk_img_orient(pool.c[i], e, &mut hd) };
                let want = match Orientation::from_exif(e as u16) {
                    Some(o) => pool.r[i].orient(o).map_err(|e| e.to_string()),
                    None => Err(format!("orientation must be 1 to 8, not {e}")),
                };
                check(code, hd, want, &mut pool);
            }
        }
    }
    for h in pool.c {
        assert_eq!(unsafe { bk_img_raster_free(h) }, BK_OK);
    }
    assert_eq!(unsafe { bk_img_sources_free(csrc) }, BK_OK);
    assert_eq!(live(), start);
});
