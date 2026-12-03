//! Guides, rulers, snapping and numbers through C against Rust (0.34 5a1): a document's guides as text (a step, the
//! canvas moving them, files keeping them), a view's ruler marks, a guide dragged out of a ruler and snapped, a
//! free transform and a crop box set by numbers, a colour sampled for the app; hostile values fail cleanly and no
//! handles are left.

use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{Input, Tool, ToolEvent, ToolSettings, Tools, TransformNumbers};
use brightkiln::imaging::doc::{Document, Guide, History, Layer, RulerUnits, View};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::ui::Platform;
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

unsafe fn take(data: *mut u8, len: usize) -> Vec<u8> {
    let v = std::slice::from_raw_parts(data, len).to_vec();
    bk_buffer_free(data, len);
    v
}

fn doc() -> Document {
    let mut d = Document::new(120, 90, Depth::U8).unwrap();
    let mut back = Raster::new(120, 90, PixelFormat::RGBA8).unwrap();
    back.fill([0.5, 0.5, 0.5, 1.0]);
    d.push(Layer::pixels("back", back)).unwrap();
    let mut card = Raster::new(40, 30, PixelFormat::RGBA8).unwrap();
    card.fill([1.0, 0.2, 0.1, 1.0]);
    d.push(Layer::pixels_at("card", card, 20, 20)).unwrap();
    d
}

unsafe fn c_doc(d: &Document) -> *mut BkImgDoc {
    let f = d.to_bkimage(&Default::default()).unwrap();
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    ok(bk_img_doc_load(f.as_ptr(), f.len(), null(), 0, null(), &mut l));
    ok(bk_img_doc_history_on(l.doc, &BkImgHistoryLimits { max_bytes: 1 << 30, max_steps: 100 }));
    l.doc
}

unsafe fn rust_doc(d: *const BkImgDoc) -> Document {
    let (mut data, mut len) = (null_mut(), 0);
    ok(bk_img_doc_to_bkimage(d, null(), 0, null(), &mut data, &mut len));
    brightkiln::imaging::doc::load(&take(data, len), &Default::default()).unwrap().document
}

unsafe fn c_guides(d: *const BkImgDoc) -> String {
    let (mut data, mut len) = (null_mut(), 0);
    ok(bk_img_doc_guides(d, &mut data, &mut len));
    String::from_utf8(take(data, len)).unwrap()
}

unsafe fn set_guides(d: *mut BkImgDoc, t: &str) -> i32 {
    bk_img_doc_set_guides(d, t.as_ptr() as *const c_char, t.len())
}

#[test]
fn guides_as_text() {
    unsafe {
        let d = c_doc(&doc());
        assert_eq!(c_guides(d), "[]");
        ok(set_guides(d, r#"[{"vertical": 30}, {"horizontal": 10.5}, {"vertical": -4}]"#));
        assert_eq!(c_guides(d), r#"[{"vertical": 30.0}, {"horizontal": 10.5}, {"vertical": -4.0}]"#);
        let mut info: BkImgHistoryInfo = std::mem::zeroed();
        ok(bk_img_doc_history_info(d, &mut info));
        assert_eq!(info.undo_steps, 1);
        // the canvas moves them; the file keeps them
        ok(bk_img_doc_crop(d, 10, 5, 50, 40, 0));
        assert_eq!(c_guides(d), r#"[{"vertical": 20.0}, {"horizontal": 5.5}, {"vertical": -14.0}]"#);
        let r = rust_doc(d);
        assert_eq!(r.guides(), &[Guide::Vertical(20.0), Guide::Horizontal(5.5), Guide::Vertical(-14.0)]);
        assert_eq!(bk_img_doc_undo(d), 1);
        assert_eq!(bk_img_doc_undo(d), 1);
        assert_eq!(c_guides(d), "[]");
        // refused, nothing changed: bad text, out of reach, too many
        ok(set_guides(d, r#"[{"horizontal": 1}]"#));
        let many = format!("[{}]", vec![r#"{"vertical": 1}"#; 4097].join(", "));
        for bad in [r#"[{"diagonal": 1}]"#, r#"[{"vertical": 2e9}]"#, "[1, 2]", "{", many.as_str()] {
            assert_eq!(set_guides(d, bad), BK_ERR_INVALID, "{bad}");
            assert_eq!(c_guides(d), r#"[{"horizontal": 1.0}]"#);
        }
        // null or empty: none
        ok(bk_img_doc_set_guides(d, null(), 0));
        assert_eq!(c_guides(d), "[]");
        assert_eq!(bk_img_doc_guides(d, null_mut(), null_mut()), BK_ERR_NULL);
        ok(bk_img_doc_free(d));
        assert_eq!(set_guides(d, "[]"), BK_ERR_HANDLE);
    }
}

#[test]
fn ruler_marks_are_rusts() {
    unsafe {
        let mut rd = doc();
        let mut meta = rd.meta().clone();
        meta.density =
            Some(brightkiln::imaging::Density { x: 300, y: 150, unit: brightkiln::imaging::DensityUnit::Inch });
        rd.set_meta(meta);
        let d = c_doc(&rd);
        let mut cv = null_mut();
        ok(bk_img_view_new(300, 200, 1.5, &mut cv));
        let mut rv = View::new(300, 200, 1.5).unwrap();
        ok(bk_img_view_update(cv, d));
        rv.update(&rd);
        for (zoom, origin, flip) in [(1.0, (0, 0), false), (3.3, (-50, 20), true), (0.2, (40, 10), false)] {
            ok(bk_img_view_set_zoom(cv, zoom, null()));
            rv.set_zoom(zoom, None).unwrap();
            ok(bk_img_view_set_origin(cv, origin.0, origin.1));
            rv.set_origin(origin.0, origin.1);
            ok(bk_img_view_set_flip(cv, flip as i32));
            rv.set_flip(flip);
            for (k, units) in RulerUnits::ALL.into_iter().enumerate() {
                for vertical in [false, true] {
                    let want = rv.ruler_marks(&rd, vertical, units);
                    let mut n = 0usize;
                    ok(bk_img_view_ruler_marks(cv, d, vertical as u8, k as u32, null_mut(), 0, &mut n));
                    assert_eq!(n, want.len());
                    let mut got = vec![BkImgRulerMark { at: 0.0, value: 0.0, major: 0, label: [0; 24] }; n];
                    ok(bk_img_view_ruler_marks(cv, d, vertical as u8, k as u32, got.as_mut_ptr(), n, &mut n));
                    for (g, w) in got.iter().zip(&want) {
                        assert_eq!((g.at, g.value, g.major == 1), (w.at, w.value, w.major));
                        let label: Vec<u8> = g.label.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
                        assert_eq!(String::from_utf8(label).unwrap(), w.label.clone().unwrap_or_default());
                    }
                }
            }
        }
        let mut n = 0usize;
        assert_eq!(bk_img_view_ruler_marks(cv, d, 0, 4, null_mut(), 0, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_img_view_ruler_marks(cv, d, 2, 0, null_mut(), 0, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_img_view_ruler_marks(cv, d, 0, 0, null_mut(), 5, &mut n), BK_ERR_NULL);
        ok(bk_img_view_free(cv));
        ok(bk_img_doc_free(d));
    }
}

/// A controller, a C document and view, and the same in Rust, driven alike.
struct Pair {
    ct: *mut BkImgTools,
    cd: *mut BkImgDoc,
    cv: *mut BkImgView,
    rt: Tools,
    rh: History,
    rv: View,
    clock: f64,
}

impl Pair {
    unsafe fn new() -> Pair {
        let rd = doc();
        let cd = c_doc(&rd);
        let mut cv = null_mut();
        ok(bk_img_view_new(480, 360, 1.0, &mut cv));
        let mut rv = View::new(480, 360, 1.0).unwrap();
        ok(bk_img_view_update(cv, cd));
        rv.update(&rd);
        ok(bk_img_view_set_zoom(cv, 2.0, null()));
        rv.set_zoom(2.0, None).unwrap();
        ok(bk_img_view_set_origin(cv, 60, 40));
        rv.set_origin(60, 40);
        let mut ct = null_mut();
        ok(bk_img_tools_new(&mut ct));
        ok(bk_img_tools_set_platform(ct, BK_UI_PLATFORM_OTHER));
        let opts = "brightkiln tools 1\ngeneral.snap = true\nmove.auto_select = false\ncrop.ratio = 3:2\n";
        ok(bk_img_tools_set_options(ct, opts.as_ptr() as *const c_char, opts.len()));
        let mut rt = Tools::new();
        rt.set_platform(Platform::Other);
        rt.set_settings(ToolSettings::from_text(opts).unwrap()).unwrap();
        let rh = History::new(rd, Default::default());
        Pair { ct, cd, cv, rt, rh, rv, clock: 0.0 }
    }

    /// A pointer event at canvas point `c` to both.
    unsafe fn pointer(&mut self, kind: u32, c: (f64, f64)) {
        self.clock += 1.0;
        let p = self.rv.to_screen(c.0, c.1);
        let n = Mods::NONE;
        let i = match kind {
            BK_IMG_INPUT_DOWN => Input::press(p.0, p.1, self.clock, n),
            BK_IMG_INPUT_MOVE => Input::drag(p.0, p.1, self.clock, true, n),
            _ => Input::release(p.0, p.1, self.clock, n),
        };
        self.rt.event(&mut self.rh, &mut self.rv, &i).unwrap();
        let s = BkImgToolSample { x: p.0, y: p.1, time: self.clock, pressure: 1.0, tilt: [0.0, 0.0] };
        let e = BkImgToolInput {
            kind,
            pointer: 0,
            device: BK_IMG_DEVICE_MOUSE,
            button: BK_IMG_BUTTON_PRIMARY,
            buttons: 1,
            mods: 0,
            samples: &s,
            sample_count: 1,
            dx: 0.0,
            dy: 0.0,
            lines: 0,
            x: 0.0,
            y: 0.0,
            key: 0,
            down: 0,
            repeat: 0,
            time: self.clock,
        };
        ok(bk_img_tools_event(self.ct, self.cd, self.cv, &e));
    }

    unsafe fn drag(&mut self, a: (f64, f64), b: (f64, f64)) {
        self.pointer(BK_IMG_INPUT_DOWN, a);
        self.follow(a, b);
    }

    /// Moves from `a` to `b` in four steps, then the release.
    unsafe fn follow(&mut self, a: (f64, f64), b: (f64, f64)) {
        for k in 1..=4 {
            let f = k as f64 / 4.0;
            self.pointer(BK_IMG_INPUT_MOVE, (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f));
        }
        self.pointer(BK_IMG_INPUT_UP, b);
    }

    unsafe fn enter(&mut self) {
        let k = brightkiln::keys::BK_K_RETURN;
        self.rt.event(&mut self.rh, &mut self.rv, &Input::key(k, true, Mods::NONE)).unwrap();
        let mut e: BkImgToolInput = std::mem::zeroed();
        (e.kind, e.key, e.down) = (BK_IMG_INPUT_KEY, k, 1);
        ok(bk_img_tools_event(self.ct, self.cd, self.cv, &e));
    }

    /// Both sides' events in one form (only the kinds this test looks at).
    unsafe fn events(&mut self) -> (Vec<String>, Vec<String>) {
        let r: Vec<String> = std::iter::from_fn(|| self.rt.poll())
            .filter_map(|e| match e {
                ToolEvent::StepMade(n) => Some(format!("step {n}")),
                ToolEvent::GuidesChanged => Some("guides".into()),
                ToolEvent::Sampled(c) => Some(format!("sampled {c:?}")),
                ToolEvent::Refused(w) => Some(format!("refused {w}")),
                _ => None,
            })
            .collect();
        let mut c = Vec::new();
        let mut e: BkImgToolEvent = std::mem::zeroed();
        while bk_img_tools_poll(self.ct, &mut e) == 1 {
            let text =
                || String::from_utf8_lossy(std::slice::from_raw_parts(e.text as *const u8, e.text_len)).into_owned();
            match e.kind {
                BK_IMG_TOOL_EVENT_STEP_MADE => c.push(format!("step {}", text())),
                BK_IMG_TOOL_EVENT_GUIDES_CHANGED => c.push("guides".into()),
                BK_IMG_TOOL_EVENT_SAMPLED => c.push(format!("sampled {:?}", e.color)),
                BK_IMG_TOOL_EVENT_REFUSED => c.push(format!("refused {}", text())),
                _ => {}
            }
        }
        (r, c)
    }

    unsafe fn same(&mut self) -> Vec<String> {
        let (r, c) = self.events();
        assert_eq!(r, c);
        assert!(rust_doc(self.cd) == *self.rh.document(), "the documents differ");
        r
    }
}

#[test]
fn tools_through_c_give_rusts_results() {
    unsafe {
        let mut p = Pair::new();
        // a guide out of the left ruler, snapped to the canvas's centre
        let at = p.rv.to_screen(-15.0, 30.0);
        ok(bk_img_tools_guide_from_ruler(p.ct, p.cd, p.cv, 0, 1, at.0, at.1));
        p.rt.guide_from_ruler(&mut p.rh, &mut p.rv, 0, true, at).unwrap();
        p.follow((-15.0, 30.0), (61.5, 30.0));
        let ev = p.same();
        assert!(ev.contains(&"step add guide".to_string()), "{ev:?}");
        assert_eq!(c_guides(p.cd), r#"[{"vertical": 60.0}]"#);
        // the card moved until its right edge meets it
        ok(bk_img_tools_set_layer(p.ct, 2));
        p.rt.set_layer(Some(brightkiln::imaging::doc::LayerId::from_u64(2)));
        p.drag((30.0, 30.0), (31.5, 30.0));
        p.same();
        // a free transform by numbers
        let mut ran = 0;
        ok(bk_img_tools_run_command(p.ct, p.cd, p.cv, c"edit.free_transform".as_ptr(), 19, &mut ran));
        assert_eq!(ran, 1);
        p.rt.run_command(&mut p.rh, &mut p.rv, "edit.free_transform").unwrap();
        let mut n = BkImgTransformNumbers::default();
        assert_eq!(bk_img_tools_transform_numbers(p.ct, &mut n), 1);
        let r = p.rt.transform_numbers().unwrap();
        assert_eq!(
            (n.x, n.y, n.width, n.height, n.angle, n.rectangle == 1),
            (r.x, r.y, r.width, r.height, r.angle, r.rectangle)
        );
        let set = BkImgTransformNumbers { x: 50.0, y: 40.0, width: 30.0, height: -40.0, angle: 90.0, rectangle: 0 };
        ok(bk_img_tools_set_transform_numbers(p.ct, p.cd, p.cv, &set));
        p.rt.set_transform_numbers(&mut p.rh, &mut p.rv, TransformNumbers::new(50.0, 40.0, 30.0, -40.0, 90.0)).unwrap();
        let mut q = [0.0f64; 8];
        assert_eq!(bk_img_tools_transform_quad(p.ct, q.as_mut_ptr()), 1);
        let rq: Vec<f64> = p.rt.transform_quad().unwrap().iter().flat_map(|c| [c.0, c.1]).collect();
        assert_eq!(q.to_vec(), rq);
        let bad = BkImgTransformNumbers { width: 0.0, ..set };
        assert_eq!(bk_img_tools_set_transform_numbers(p.ct, p.cd, p.cv, &bad), BK_ERR_INVALID);
        assert_eq!(bk_img_tools_set_transform_numbers(p.ct, p.cd, p.cv, null()), BK_ERR_NULL);
        p.enter();
        p.same();
        assert_eq!(bk_img_tools_transform_numbers(p.ct, &mut n), 0);
        // a colour sampled for the app
        ok(bk_img_tools_sample_once(p.ct, p.cd, p.cv));
        p.rt.sample_once(&mut p.rh, &mut p.rv);
        assert_eq!(bk_img_tools_sampling(p.ct), 1);
        p.drag((50.0, 40.0), (50.0, 40.0));
        let ev = p.same();
        assert!(ev.iter().any(|e| e.starts_with("sampled")), "{ev:?}");
        assert_eq!(bk_img_tools_sampling(p.ct), 0);
        // a crop box: drawn with the ratio, then by numbers, then committed
        ok(bk_img_tools_set_tool(p.ct, p.cd, p.cv, BK_IMG_TOOL_CROP));
        p.rt.set_tool_with(&mut p.rh, &mut p.rv, Tool::Crop);
        p.drag((10.0, 10.0), (70.0, 20.0));
        let mut b = [0.0f64; 5];
        assert_eq!(bk_img_tools_crop_box(p.ct, b.as_mut_ptr()), 1);
        let ((cx, cy), w, h, a) = p.rt.crop_box().unwrap();
        assert_eq!(b, [cx, cy, w as f64, h as f64, a]);
        assert_eq!((w, h), (60, 40));
        let set = [55.0, 40.0, 70.0, 50.0, 0.0];
        ok(bk_img_tools_set_crop_box(p.ct, p.cd, p.cv, set.as_ptr()));
        p.rt.set_crop_box(&mut p.rh, &mut p.rv, (55.0, 40.0), 70.0, 50.0, 0.0).unwrap();
        assert_eq!(bk_img_tools_set_crop_box(p.ct, p.cd, p.cv, null()), BK_ERR_NULL);
        let far = [0.0, 0.0, 2e7, 1.0, 0.0];
        assert_eq!(bk_img_tools_set_crop_box(p.ct, p.cd, p.cv, far.as_ptr()), BK_ERR_INVALID);
        p.enter();
        p.same();
        let mut w2 = 0u32;
        let mut h2 = 0u32;
        ok(bk_img_doc_info(p.cd, &mut w2, &mut h2, null_mut()));
        assert_eq!((w2, h2), (70, 50));
        assert_eq!(bk_img_tools_guide_from_ruler(p.ct, p.cd, p.cv, 0, 2, 0.0, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_img_tools_guide_from_ruler(p.ct, p.cd, p.cv, 0, 1, f64::NAN, 0.0), BK_ERR_INVALID);
        ok(bk_img_tools_free(p.ct));
        ok(bk_img_view_free(p.cv));
        ok(bk_img_doc_free(p.cd));
    }
    assert_eq!(bk_img_tools_live_handles(), 0);
}
