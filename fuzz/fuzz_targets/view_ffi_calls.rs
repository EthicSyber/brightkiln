#![no_main]
//! Canvas views through C (0.34 3a3): a byte picks a `bk_img_view_*` call (zoom, steps, fits, pan, origin, size,
//! settings text, ants, updates, cancels, waits, renders, the mapping, document changes) made on a C view and the
//! same call on a Rust `View`; every result code, zoom, origin, mapped point and rendered pixel must agree, and
//! fuzzed settings text is either refused or read without harm.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{Document, Grid, Guide, Outline, View, ViewSettings};
use brightkiln::imaging::Depth;
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn get(&mut self) -> u8 {
        match self.0.split_first() {
            Some((&b, rest)) => {
                self.0 = rest;
                b
            }
            None => 0,
        }
    }
    fn f64(&mut self) -> f64 {
        let mut b = [0u8; 8];
        for x in &mut b {
            *x = self.get();
        }
        f64::from_le_bytes(b)
    }
}

unsafe fn c_doc(d: &Document) -> *mut BkImgDoc {
    let f = d.to_bkimage(&Default::default()).unwrap();
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    assert_eq!(bk_img_doc_load(f.as_ptr(), f.len(), null(), 0, null(), &mut l), BK_OK);
    l.doc
}

unsafe fn pixels(r: *mut BkImgRaster, w: u32, h: u32) -> Vec<u8> {
    let mut f = std::mem::zeroed::<BkImgPixelFormat>();
    let (mut rw, mut rh) = (0, 0);
    assert_eq!(bk_img_raster_info(r, &mut rw, &mut rh, &mut f), BK_OK);
    assert_eq!((rw, rh), (w, h));
    let mut buf = vec![0u8; w as usize * h as usize * 4];
    if !buf.is_empty() {
        assert_eq!(bk_img_raster_read(r, null(), &f, buf.as_mut_ptr(), buf.len(), w as usize * 4), BK_OK);
    }
    bk_img_raster_free(r);
    buf
}

fn settings(k: u8, doc: &Document) -> (String, ViewSettings, Vec<Guide>) {
    let mut s = ViewSettings::default();
    match k % 4 {
        0 => (String::from("{}"), s, Vec::new()),
        1 => {
            s.grid = Some(Grid::new(7.0, 3));
            s.outline = Outline::Static([9, 9, 9]);
            (r#"{"grid": {"spacing": 7, "subdivisions": 3}, "outline": {"static": [9, 9, 9]}}"#.into(), s, Vec::new())
        }
        2 => {
            s.edge = None;
            s.pixel_grid = Some(1.5);
            s.outline = Outline::None;
            let g = vec![Guide::Horizontal(12.5), Guide::Vertical(-1.0)];
            let t = r#"{"edge": null, "pixel_grid": 1.5, "outline": "none", "guides": [{"horizontal": 12.5}, {"vertical": -1}]}"#;
            (t.into(), s, g)
        }
        _ => {
            s.bounds = doc.ids().first().copied();
            s.checker_size = 2.0;
            let t = match s.bounds {
                Some(id) => format!(r#"{{"bounds": {}, "checker_size": 2}}"#, id.get()),
                None => r#"{"checker_size": 2}"#.into(),
            };
            (t, s, Vec::new())
        }
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let depth = if data[8] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let (w, h) = (1 + data[9] as u32 * 2, 1 + data[10] as u32 * 2);
    let mut doc = doc_fix::random_doc(seed, w, h, depth, 1 + (data[11] % 4) as u32);
    let scale = [1.0, 2.0, 1.25, 0.5][(data[8] >> 1) as usize % 4];
    let (vw, vh) = (16 + data[9] as u32 % 80, 16 + data[10] as u32 % 60);
    let mut rng = doc_fix::Lcg(seed ^ 0xc0de);
    let mut b = Bytes(&data[12..data.len().min(80)]);
    unsafe {
        let mut cd = c_doc(&doc);
        let mut cv = null_mut();
        assert_eq!(bk_img_view_new(vw, vh, scale, &mut cv), BK_OK);
        let mut rv = View::new(vw, vh, scale).unwrap();
        bk_img_view_set_threads(cv, 1 + (data[8] >> 3) as u32 % 2);
        rv.set_threads(1);
        let same = |cv: *mut BkImgView, rv: &View| {
            let (mut z, mut x, mut y) = (0.0, 0, 0);
            assert_eq!(bk_img_view_zoom(cv, &mut z), BK_OK);
            assert_eq!(bk_img_view_origin(cv, &mut x, &mut y), BK_OK);
            assert_eq!((z.to_bits(), (x, y)), (rv.zoom().to_bits(), rv.origin()));
        };
        while !b.0.is_empty() {
            let op = b.get();
            match op % 14 {
                0 => {
                    let z = b.f64();
                    let a = [b.f64(), b.f64()];
                    let anchor = if op & 16 == 16 { a.as_ptr() } else { null() };
                    let c = bk_img_view_set_zoom(cv, z, anchor);
                    let r = rv.set_zoom(z, (op & 16 == 16).then_some((a[0], a[1])));
                    assert_eq!(c == BK_OK, r.is_ok());
                }
                1 => {
                    let z = f64::from_bits(rng.next_u32() as u64 | ((0x3f6 + (op as u64 >> 4) % 18) << 52));
                    assert_eq!(bk_img_view_set_zoom(cv, z, null()), BK_OK);
                    rv.set_zoom(z, None).unwrap();
                }
                2 => {
                    let n = b.get() as i8 as i32;
                    assert_eq!(bk_img_view_zoom_step(cv, n, null()), BK_OK);
                    rv.zoom_step(n, None).unwrap();
                }
                3 => {
                    let (dx, dy) = (b.f64(), b.f64());
                    let c = bk_img_view_pan_by(cv, dx, dy);
                    assert_eq!(c == BK_OK, rv.pan_by(dx, dy).is_ok());
                }
                4 => {
                    let (x, y) = (b.f64() as i64, (b.get() as i64 - 128) * 37);
                    bk_img_view_set_origin(cv, x, y);
                    rv.set_origin(x, y);
                }
                5 => {
                    let (nw, nh) = (b.get() as u32, b.get() as u32 % 90);
                    let s = [1.0, 2.0, 0.25, 16.0, f64::NAN, 0.1][b.get() as usize % 6];
                    let c = bk_img_view_set_size(cv, nw, nh, s);
                    assert_eq!(c == BK_OK, rv.set_size(nw, nh, s).is_ok());
                }
                6 => {
                    let (t, s, g) = settings(b.get(), &doc);
                    assert_eq!(bk_img_view_set_settings(cv, t.as_ptr() as *const c_char, t.len()), BK_OK);
                    rv.set_settings(s).unwrap();
                    rv.set_guides(g).unwrap();
                }
                7 => {
                    // fuzzed text: refused, or read (then both go back to known settings)
                    let n = b.get() as usize % 24;
                    let t: Vec<u8> = (0..n).map(|_| b.get()).collect();
                    if bk_img_view_set_settings(cv, t.as_ptr() as *const c_char, t.len()) == BK_OK {
                        let (t, s, g) = settings(0, &doc);
                        assert_eq!(bk_img_view_set_settings(cv, t.as_ptr() as *const c_char, t.len()), BK_OK);
                        rv.set_settings(s).unwrap();
                        rv.set_guides(g).unwrap();
                    }
                }
                8 => {
                    let p = b.get();
                    bk_img_view_set_ants_phase(cv, p);
                    rv.set_ants_phase(p);
                }
                9 => {
                    bk_img_view_update(cv, cd);
                    rv.update(&doc);
                    match b.get() % 3 {
                        0 => {
                            bk_img_view_cancel(cv);
                        }
                        1 => {
                            bk_img_view_wait(cv, b.get() as i64 % 3, null_mut());
                        }
                        _ => {}
                    }
                }
                10 => {
                    let mut r = null_mut();
                    assert_eq!(bk_img_view_render(cv, cd, &mut r), BK_OK);
                    let want = rv.render(&doc).unwrap().to_bytes();
                    let (w, h) = rv.size();
                    assert!(pixels(r, w, h) == want, "the pixels differ");
                }
                11 => {
                    let (x, y) = (b.f64(), b.f64());
                    let (mut cx, mut cy) = (0.0, 0.0);
                    assert_eq!(bk_img_view_to_canvas(cv, x, y, &mut cx, &mut cy), BK_OK);
                    let (rx, ry) = rv.to_canvas(x, y);
                    assert_eq!((cx.to_bits(), cy.to_bits()), (rx.to_bits(), ry.to_bits()));
                    let (px, py) = (x as i64, y as i64);
                    let (mut ax, mut ay) = (0, 0);
                    assert_eq!(bk_img_view_pixel_at(cv, px, py, &mut ax, &mut ay), BK_OK);
                    assert_eq!((ax, ay), rv.pixel_at(px, py));
                }
                12 => {
                    let c = doc_fix::command(&mut rng, &doc);
                    let mut hist = brightkiln::imaging::doc::History::new(doc.clone(), Default::default());
                    if hist.apply(c).is_ok() {
                        doc = hist.into_document();
                        bk_img_doc_free(cd);
                        cd = c_doc(&doc);
                    }
                }
                _ => match b.get() % 3 {
                    0 => {
                        assert_eq!(bk_img_view_fit(cv, cd), BK_OK);
                        rv.fit(&doc);
                    }
                    1 => {
                        let mut f = 0;
                        assert_eq!(bk_img_view_fit_selection(cv, cd, &mut f), BK_OK);
                        assert_eq!(f == 1, rv.fit_selection(&doc));
                    }
                    _ => {
                        let r =
                            BkImgRect { x: b.get() as u32, y: b.get() as u32, w: b.get() as u32, h: b.get() as u32 };
                        let c = bk_img_view_fit_rect(cv, cd, &r);
                        let rr = brightkiln::Rect { x: r.x as i32, y: r.y as i32, w: r.w as i32, h: r.h as i32 };
                        assert_eq!(c == BK_OK, rv.fit_rect(&doc, rr).is_ok());
                    }
                },
            }
            same(cv, &rv);
        }
        let mut r = null_mut();
        assert_eq!(bk_img_view_render(cv, cd, &mut r), BK_OK);
        let (w, h) = rv.size();
        assert!(pixels(r, w, h) == rv.render(&doc).unwrap().to_bytes(), "the final pixels differ");
        drop(rv);
        assert_eq!(bk_img_view_free(cv), BK_OK);
        bk_img_doc_free(cd);
        assert_eq!(bk_img_view_live_threads(), 0);
    }
});
