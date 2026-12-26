#![no_main]
//! The game layer's C API driven by bytes (0.36): each byte picks a call (surfaces made, drawn on, blitted,
//! resized and freed; the built-in font drawn; font sets, rich texts and layouts made, laid out and drawn; timers,
//! sprite animations, tile layers and colliders, and particle sets made, used and freed; displays called with
//! handles that are not live) on a small pool of handles, with arguments from the next bytes. Displays are never
//! opened (no window system under the fuzzer). Nothing may panic; drawing must give the pixels the same calls give
//! in Rust; every handle freed, made up, null or of another kind must be refused (`BK_ERR_HANDLE`, or
//! `BK_ERR_NULL` for null), never read; and after each input every kind's live count is back where it started.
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
    fn i(&mut self) -> i32 {
        self.get() as i8 as i32
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes([self.get(), self.get(), self.get(), self.get()])
    }
    fn done(&self) -> bool {
        self.0.is_empty()
    }
}

/// The kinds of handle the target makes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Surface,
    Font,
    FontSet,
    Rich,
    Layout,
    Timers,
    Anim,
    TileLayer,
    Collider,
    Particles,
    Zone,
    Watch,
}

const KINDS: [Kind; 12] = [
    Kind::Surface,
    Kind::Font,
    Kind::FontSet,
    Kind::Rich,
    Kind::Layout,
    Kind::Timers,
    Kind::Anim,
    Kind::TileLayer,
    Kind::Collider,
    Kind::Particles,
    Kind::Zone,
    Kind::Watch,
];

/// Every kind's live count, in `KINDS` order (and buffers last).
fn live() -> [usize; 13] {
    [
        bk_surface_live_handles(),
        bk_font_live_handles(),
        bk_font_set_live_handles(),
        bk_rich_text_live_handles(),
        bk_layout_live_handles(),
        bk_timers_live_handles(),
        bk_animation_live_handles(),
        bk_tile_layer_live_handles(),
        bk_tile_collider_live_handles(),
        bk_particle_set_live_handles(),
        bk_time_zone_live_handles(),
        bk_folder_watch_live_handles(),
        bk_buffer_live_handles(),
    ]
}

/// A cheap call taking a handle of `kind` that changes nothing: its status. A handle that is not that kind's live
/// one must be refused.
unsafe fn poke(kind: Kind, h: usize) -> i32 {
    let mut n = 0usize;
    let mut u = 0u32;
    let mut d = 0f64;
    let (mut fw, mut fh) = (0f32, 0f32);
    match kind {
        Kind::Surface => {
            let (mut x, mut y, mut w, mut hh) = (0, 0, 0, 0);
            bk_surface_clip(h as *const Surface, &mut x, &mut y, &mut w, &mut hh)
        }
        Kind::Font => {
            let (mut w, mut hh) = (0i32, 0i32);
            bk_font_measure(h as *mut Font, b"a".as_ptr() as *const c_char, 1, 10.0, &mut w, &mut hh)
        }
        Kind::FontSet => bk_font_set_family_count(h as *const BkFontSet, &mut n),
        Kind::Rich => bk_rich_text_span_count(h as *const BkRichText, &mut n),
        Kind::Layout => bk_layout_size(h as *const BkLayout, &mut fw, &mut fh),
        Kind::Timers => bk_timers_advance(h as *mut Timers, 1),
        Kind::Anim => bk_animation_time(h as *const Animation, &mut d),
        Kind::TileLayer => bk_tile_layer_size(h as *const BkTileLayer, &mut u, &mut u),
        Kind::Collider => bk_tile_collider_chunk(h as *const BkTileCollider, &mut u),
        Kind::Particles => bk_particle_set_len(h as *const BkParticleSet, &mut n),
        Kind::Zone => bk_time_zone_name(h as *const platform::TimeZone, null_mut(), 0, &mut n),
        Kind::Watch => bk_folder_watch_is_live(h as *const BkFolderWatch),
    }
}

/// Frees a handle of `kind`: its status.
unsafe fn free(kind: Kind, h: usize) -> i32 {
    match kind {
        Kind::Surface => bk_surface_free(h as *mut Surface),
        Kind::Font => bk_font_free(h as *mut Font),
        Kind::FontSet => bk_font_set_free(h as *mut BkFontSet),
        Kind::Rich => bk_rich_text_free(h as *mut BkRichText),
        Kind::Layout => bk_layout_free(h as *mut BkLayout),
        Kind::Timers => bk_timers_free(h as *mut Timers),
        Kind::Anim => bk_animation_free(h as *mut Animation),
        Kind::TileLayer => bk_tile_layer_free(h as *mut BkTileLayer),
        Kind::Collider => bk_tile_collider_free(h as *mut BkTileCollider),
        Kind::Particles => bk_particle_set_free(h as *mut BkParticleSet),
        Kind::Zone => bk_time_zone_free(h as *mut platform::TimeZone),
        Kind::Watch => bk_folder_watch_free(h as *mut BkFolderWatch),
    }
}

/// Every display call with a status, given a handle that is not a live display: none may succeed.
unsafe fn displays(d: usize) {
    let p = d as *mut Display;
    let null_given = d == 0;
    let refused = |what: &str, code: i32| {
        if null_given {
            assert!(code == BK_ERR_NULL || code == BK_ERR_HANDLE, "{what} on null gave {code}");
        } else {
            assert_eq!(code, BK_ERR_HANDLE, "{what} on {d:#x}");
        }
    };
    let mut s = null_mut();
    refused("bk_display_surface", bk_display_surface(p, &mut s));
    assert!(s.is_null());
    refused("bk_display_flip", bk_display_flip(p));
    refused("bk_display_set_size", bk_display_set_size(p, 10, 10));
    refused("bk_display_set_title", bk_display_set_title(p, c"t".as_ptr()));
    refused("bk_display_set_key_repeat", bk_display_set_key_repeat(p, 1));
    refused("bk_display_set_cursor_visible", bk_display_set_cursor_visible(p, 0));
    refused("bk_display_set_cursor", bk_display_set_cursor(p, 1));
    refused("bk_display_set_cursor_grab", bk_display_set_cursor_grab(p, 1));
    refused("bk_display_set_resizable", bk_display_set_resizable(p, 1));
    refused("bk_display_set_min_size", bk_display_set_min_size(p, 1, 1));
    refused("bk_display_set_max_size", bk_display_set_max_size(p, 9, 9));
    refused("bk_display_set_surface_mode", bk_display_set_surface_mode(p, 1, 0));
    refused("bk_display_set_window_mode", bk_display_set_window_mode(p, 0, -1, null()));
    let mut pressed = [0i32; 4];
    let mut count = 0usize;
    refused("bk_display_pressed_keys", bk_display_pressed_keys(p, pressed.as_mut_ptr(), 4, &mut count));
    let mut ps = std::mem::zeroed::<PointerState>();
    refused("bk_display_pointer_state", bk_display_pointer_state(p, &mut ps));
    let mut buf = [0u8; 16];
    let mut len = 0usize;
    refused("bk_display_drop_path", bk_display_drop_path(p, 1, buf.as_mut_ptr(), buf.len(), &mut len));
    let mut f = 0f64;
    refused("bk_display_scale_factor", bk_display_scale_factor(p, &mut f));
    let (mut w, mut h) = (0u32, 0u32);
    refused("bk_display_window_size", bk_display_window_size(p, &mut w, &mut h));
    let mut m = 0u32;
    refused("bk_display_current_monitor", bk_display_current_monitor(p, &mut m));
    let mut info = std::mem::zeroed::<window_size::MonitorInfo>();
    refused("bk_display_monitor_info", bk_display_monitor_info(p, 0, &mut info));
    let mut icc = null_mut();
    refused("bk_display_monitor_profile", bk_display_monitor_profile(p, 0, &mut icc, &mut len));
    let mut profile = null_mut();
    refused("bk_display_pixel_profile", bk_display_pixel_profile(p, &mut profile));
    assert!(icc.is_null() && profile.is_null());
    let (path, path_len) = (c"/a".as_ptr(), 2usize);
    refused("bk_display_drag_files", bk_display_drag_files(p, &path, &path_len, 1));
    refused("bk_display_monitor_name", bk_display_monitor_name(p, 0, buf.as_mut_ptr(), buf.len(), &mut len));
    let mut modes = [std::mem::zeroed::<window_size::VideoMode>(); 2];
    refused("bk_display_video_modes", bk_display_video_modes(p, 0, modes.as_mut_ptr(), 2, &mut count));
    let mut ev = std::mem::zeroed::<InputEvent>();
    refused("bk_display_poll", bk_display_poll(p, &mut ev));
    // Calls giving a value: negative (an error) for the status ones, never a crash for the rest.
    assert!(bk_display_key_down(p, 4) <= 0);
    assert!(bk_display_window_mode(p) < 0);
    assert!(bk_display_surface_mode(p) < 0);
    assert!(bk_display_high_dpi(p) < 0);
    assert!(bk_display_monitor_count(p) < 0);
    assert!(bk_display_window_mode_changing(p) <= 0);
    assert!(bk_display_has_on_frame(p) <= 0);
    let _ = (bk_display_cursor(p), bk_display_window_id(p));
    if !null_given {
        assert_eq!(bk_display_close(p), BK_ERR_HANDLE);
    }
}

/// A surface handle with what the same calls give in Rust.
struct Surf {
    h: *mut Surface,
    shadow: Surface,
}

impl Surf {
    /// The handle's pixels against the shadow's.
    unsafe fn check(&self) {
        let (w, h) = (bk_surface_width(self.h), bk_surface_height(self.h));
        assert_eq!((w, h), (self.shadow.width(), self.shadow.height()));
        let p = bk_surface_pixels(self.h);
        let n = w as usize * h as usize * 4;
        let got = if n == 0 { &[][..] } else { std::slice::from_raw_parts(p, n) };
        assert!(got == self.shadow.as_bytes(), "pixels differ from Rust's");
    }
    /// Takes the handle's pixels as the shadow's (after a call Rust is not asked to repeat: text, tiles, particles).
    unsafe fn adopt(&mut self) {
        let (w, h) = (bk_surface_width(self.h), bk_surface_height(self.h));
        let p = bk_surface_pixels(self.h);
        let n = w as usize * h as usize * 4;
        let px = if n == 0 { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() };
        self.shadow = Surface::from_rgba(w, h, px).expect("the handle's own size");
    }
}

#[derive(Default)]
struct Pool {
    surfs: Vec<Surf>,
    /// Every other live handle with its kind.
    live: Vec<(Kind, usize)>,
    /// Handles freed during this input, with their kind.
    dead: Vec<(Kind, usize)>,
    font_data: Vec<u8>,
}

impl Pool {
    fn pick(&self, b: &mut Bytes, kind: Kind) -> Option<usize> {
        let of: Vec<usize> = self.live.iter().filter(|(k, _)| *k == kind).map(|&(_, h)| h).collect();
        if of.is_empty() {
            None
        } else {
            Some(of[b.get() as usize % of.len()])
        }
    }
    fn surf(&mut self, b: &mut Bytes) -> Option<usize> {
        if self.surfs.is_empty() {
            None
        } else {
            Some(b.get() as usize % self.surfs.len())
        }
    }
    fn add(&mut self, kind: Kind, h: usize) {
        assert_ne!(h, 0, "{kind:?} made without a handle");
        self.live.push((kind, h));
    }
    unsafe fn drop_one(&mut self, kind: Kind, h: usize) {
        assert_eq!(free(kind, h), BK_OK, "freeing a live {kind:?}");
        self.live.retain(|&(k, x)| !(k == kind && x == h));
        self.dead.push((kind, h));
    }
}

const MAX: usize = 6;

fuzz_target!(|data: &[u8]| {
    let mut b = Bytes(data);
    let before = live();
    let mut pool = Pool::default();
    unsafe {
        let mut n = 0usize;
        let p = bk_font_builtin_data(&mut n);
        pool.font_data = std::slice::from_raw_parts(p, n).to_vec();
    }
    let mut steps = 0;
    while !b.done() && steps < 200 {
        steps += 1;
        let op = b.get() % 25;
        unsafe {
            match op {
                // ---- surfaces, checked against Rust
                0 => {
                    if pool.surfs.len() >= MAX {
                        continue;
                    }
                    let (w, h) = (b.get() as u32 % 40, b.get() as u32 % 40);
                    let mut s = null_mut();
                    let code = bk_surface_new(w, h, &mut s);
                    assert_eq!(code, BK_OK);
                    let shadow = Surface::try_new(w, h).expect("a small surface");
                    pool.surfs.push(Surf { h: s, shadow });
                }
                1 => {
                    let Some(i) = pool.surf(&mut b) else { continue };
                    let c = b.u32();
                    assert_eq!(bk_surface_fill(pool.surfs[i].h, c), BK_OK);
                    pool.surfs[i].shadow.fill(Color::from_u32(c));
                    pool.surfs[i].check();
                }
                2 => {
                    let Some(i) = pool.surf(&mut b) else { continue };
                    let (x, y, c) = (b.i(), b.i(), b.u32());
                    assert_eq!(bk_surface_set_pixel(pool.surfs[i].h, x, y, c), BK_OK);
                    pool.surfs[i].shadow.set(x, y, Color::from_u32(c));
                    pool.surfs[i].check();
                }
                3 => {
                    let Some(i) = pool.surf(&mut b) else { continue };
                    let (x, y, w, h, c) = (b.i(), b.i(), b.i(), b.i(), b.u32());
                    assert_eq!(bk_draw_rect(pool.surfs[i].h, x, y, w, h, c), BK_OK);
                    pool.surfs[i].shadow.rect(Rect { x, y, w, h }, Color::from_u32(c));
                    pool.surfs[i].check();
                }
                4 => {
                    let (Some(i), Some(j)) = (pool.surf(&mut b), pool.surf(&mut b)) else { continue };
                    let (x, y) = (b.i(), b.i());
                    let code = bk_blit(pool.surfs[i].h, pool.surfs[j].h, x, y);
                    if i == j {
                        assert_eq!(code, BK_ERR_INVALID, "a surface drawn onto itself");
                    } else {
                        assert_eq!(code, BK_OK);
                        let src = pool.surfs[j].shadow.clone();
                        pool.surfs[i].shadow.blit(&src, x, y);
                    }
                    pool.surfs[i].check();
                }
                5 => {
                    let Some(i) = pool.surf(&mut b) else { continue };
                    let (w, h) = (b.get() as u32 % 40, b.get() as u32 % 40);
                    assert_eq!(bk_surface_resize(pool.surfs[i].h, w, h), BK_OK);
                    assert!(pool.surfs[i].shadow.resize(w, h));
                    pool.surfs[i].check();
                }
                6 => {
                    let Some(i) = pool.surf(&mut b) else { continue };
                    let s = pool.surfs.swap_remove(i);
                    assert_eq!(bk_surface_free(s.h), BK_OK);
                    pool.dead.push((Kind::Surface, s.h as usize));
                }
                7 => {
                    let Some(i) = pool.surf(&mut b) else { continue };
                    let mut out = null_mut();
                    let mut len = 0usize;
                    let code = bk_surface_encode_png(pool.surfs[i].h, &mut out, &mut len);
                    if pool.surfs[i].shadow.width() == 0 || pool.surfs[i].shadow.height() == 0 {
                        // PNG holds no empty picture
                        assert!(code != BK_OK && out.is_null(), "an empty surface encoded: {code}");
                        continue;
                    }
                    assert_eq!(code, BK_OK);
                    assert_eq!(bk_buffer_free(out, len.wrapping_add(1)), BK_ERR_INVALID, "a wrong length");
                    assert_eq!(bk_buffer_free(out, len), BK_OK);
                    assert_eq!(bk_buffer_free(out, len), BK_ERR_HANDLE, "a buffer freed twice");
                }
                // ---- fonts and the text engine
                8 => {
                    if pool.live.len() >= 4 * MAX {
                        continue;
                    }
                    let mut f = null_mut();
                    assert_eq!(bk_font_builtin(&mut f), BK_OK);
                    pool.add(Kind::Font, f as usize);
                }
                9 => {
                    let (Some(f), Some(i)) = (pool.pick(&mut b, Kind::Font), pool.surf(&mut b)) else { continue };
                    let t = ["Hi", "kiln", "é 👍", ""][b.get() as usize % 4];
                    let (x, y, px, c) = (b.i(), b.i(), (b.get() % 48) as f32, b.u32());
                    let code = bk_font_draw(
                        f as *mut Font,
                        pool.surfs[i].h,
                        t.as_ptr() as *const c_char,
                        t.len(),
                        x,
                        y,
                        px,
                        c,
                    );
                    assert_ne!(code, BK_ERR_HANDLE, "font draw on live handles");
                    pool.surfs[i].adopt();
                }
                10 => {
                    if pool.live.len() >= 4 * MAX {
                        continue;
                    }
                    let mut s = null_mut();
                    assert_eq!(bk_font_set_new(&mut s), BK_OK);
                    let (mut first, mut count) = (0u32, 0u32);
                    let fam = b"Kiln";
                    let d = &pool.font_data;
                    let code = bk_font_set_add_bytes(
                        s,
                        d.as_ptr(),
                        d.len(),
                        fam.as_ptr() as *const c_char,
                        fam.len(),
                        &mut first,
                        &mut count,
                    );
                    assert_eq!(code, BK_OK);
                    pool.add(Kind::FontSet, s as usize);
                }
                11 => {
                    if pool.live.len() >= 4 * MAX {
                        continue;
                    }
                    let t = ["Hello, world", "AV To\tkern\nlines", "e\u{301} 👍🏽 日本語", ""][b.get() as usize % 4];
                    let css = ["", "font-size: 18px", "font-family: Kiln; color: #c02020"][b.get() as usize % 3];
                    let mut r = null_mut();
                    let code = bk_rich_text_new(
                        t.as_ptr() as *const c_char,
                        t.len(),
                        css.as_ptr() as *const c_char,
                        css.len(),
                        &mut r,
                    );
                    assert_eq!(code, BK_OK);
                    pool.add(Kind::Rich, r as usize);
                }
                12 => {
                    if pool.live.len() >= 4 * MAX {
                        continue;
                    }
                    let (Some(s), Some(r)) = (pool.pick(&mut b, Kind::FontSet), pool.pick(&mut b, Kind::Rich)) else {
                        continue;
                    };
                    let o = ["", r#"{"width": 40}"#, r#"{"align": "center"}"#][b.get() as usize % 3];
                    let mut l = null_mut();
                    let code = bk_font_set_layout(
                        s as *const BkFontSet,
                        r as *const BkRichText,
                        o.as_ptr() as *const c_char,
                        o.len(),
                        &mut l,
                    );
                    assert_eq!(code, BK_OK);
                    pool.add(Kind::Layout, l as usize);
                }
                13 => {
                    let (Some(l), Some(i)) = (pool.pick(&mut b, Kind::Layout), pool.surf(&mut b)) else { continue };
                    if b.get() & 1 == 1 {
                        assert_eq!(bk_layout_set_width(l as *mut BkLayout, (b.get() % 64) as f32), BK_OK);
                    }
                    let (x, y) = (b.i(), b.i());
                    assert_eq!(bk_layout_draw(l as *const BkLayout, pool.surfs[i].h, x, y), BK_OK);
                    pool.surfs[i].adopt();
                }
                // ---- timers and animations
                14 => {
                    if let Some(t) = pool.pick(&mut b, Kind::Timers) {
                        let t = t as *mut Timers;
                        let mut id = 0;
                        assert_eq!(bk_timers_add(t, b.get() as u64, b.get() as u64 % 3, &mut id), BK_OK);
                        assert_eq!(bk_timers_advance(t, b.get() as u64), BK_OK);
                        let mut out = [0u32; 8];
                        let got = bk_timers_poll(t, out.as_mut_ptr(), out.len());
                        assert!(got <= out.len());
                        if b.get() & 1 == 1 {
                            let code = bk_timers_cancel(t, id); // 1 if it was active, 0 if it had fired
                            assert!(code == 0 || code == 1, "cancel gave {code}");
                        }
                    } else if pool.live.len() < 4 * MAX {
                        let mut t = null_mut();
                        assert_eq!(bk_timers_new(1, &mut t), BK_OK);
                        pool.add(Kind::Timers, t as usize);
                    }
                }
                15 => {
                    if let Some(a) = pool.pick(&mut b, Kind::Anim) {
                        let a = a as *mut Animation;
                        let code = bk_animation_update(a, (b.get() as f64) / 16.0);
                        assert_eq!(code, BK_OK);
                        let (mut f, mut s, mut t) = (0u32, 0usize, 0f64);
                        assert_eq!(bk_animation_frame(a, &mut f), BK_OK);
                        assert_eq!(bk_animation_step(a, &mut s), BK_OK);
                        assert_eq!(bk_animation_time(a, &mut t), BK_OK);
                        assert!(t.is_finite() && t >= 0.0);
                    } else if pool.live.len() < 4 * MAX {
                        let n = b.get() as usize % 4;
                        let frames: Vec<u32> = (0..n).map(|_| b.get() as u32).collect();
                        let secs: Vec<f64> = (0..n).map(|_| (b.get() as i8 as f64) / 8.0).collect();
                        let mut a = null_mut();
                        let code = bk_animation_new(frames.as_ptr(), secs.as_ptr(), n, b.get() as u32 % 4, &mut a);
                        if code == BK_OK {
                            pool.add(Kind::Anim, a as usize);
                        } else {
                            assert!(a.is_null(), "an animation given out with {code}");
                        }
                    }
                }
                // ---- tiles
                16 => {
                    if let Some(l) = pool.pick(&mut b, Kind::TileLayer) {
                        let l = l as *mut BkTileLayer;
                        let (x, y, id) = (b.get() as u32 % 12, b.get() as u32 % 12, b.get() as u32);
                        let code = bk_tile_layer_set(l, x, y, id);
                        assert!(code == BK_OK || code == BK_ERR_INVALID);
                        let code = bk_tile_layer_fill_rect(l, b.get() as u32 % 8, 0, b.get() as u32 % 8, 2, 1);
                        assert!(code == BK_OK || code == BK_ERR_INVALID);
                        if let Some(c) = pool.pick(&mut b, Kind::Collider) {
                            // A collider rebuilt from another layer of another size is fine or refused, never a crash.
                            let mut changed = 0;
                            let code = bk_tile_collider_rebuild(c as *mut BkTileCollider, l, &mut changed);
                            assert!(code == BK_OK || code == BK_ERR_INVALID, "rebuild gave {code}");
                        } else if pool.live.len() < 4 * MAX {
                            let mut c = null_mut();
                            let code =
                                bk_tile_collider_new(l, BK_TILE_SOLID_ANY, null(), 0, b.get() as u32 % 5, &mut c);
                            assert_eq!(code, BK_OK);
                            pool.add(Kind::Collider, c as usize);
                        }
                    } else if pool.live.len() < 4 * MAX {
                        let (w, h) = (b.get() as u32 % 12, b.get() as u32 % 12);
                        let mut l = null_mut();
                        let code = bk_tile_layer_new(w, h, 1.0 + (b.get() % 16) as f32, 8.0, &mut l);
                        if code == BK_OK {
                            pool.add(Kind::TileLayer, l as usize);
                        } else {
                            assert!(l.is_null(), "a layer given out with {code}");
                        }
                    }
                }
                17 => {
                    let Some(c) = pool.pick(&mut b, Kind::Collider) else { continue };
                    let mut rects = [BkAabb::default(); 8];
                    let mut count = 0;
                    assert_eq!(
                        bk_tile_collider_rects(c as *const BkTileCollider, rects.as_mut_ptr(), 8, &mut count),
                        BK_OK
                    );
                }
                // ---- particles
                18 => {
                    if let Some(s) = pool.pick(&mut b, Kind::Particles) {
                        let s = s as *mut BkParticleSet;
                        let mut cfg = std::mem::zeroed::<BkEmitterConfig>();
                        assert_eq!(bk_emitter_config_init(&mut cfg), BK_OK);
                        let mut id = 0;
                        let pos = BkVec2 { x: b.i() as f32, y: b.i() as f32 };
                        assert_eq!(bk_particle_set_spawn(s, &cfg, pos, &mut id), BK_OK);
                        assert_eq!(bk_particle_set_update(s, (b.get() as f32) / 64.0), BK_OK);
                        if let Some(i) = pool.surf(&mut b) {
                            let mut style = std::mem::zeroed::<BkParticleStyle>();
                            assert_eq!(bk_particle_style_init(&mut style), BK_OK);
                            let code = bk_surface_draw_particle_set(pool.surfs[i].h, s, &style, null(), null());
                            assert_eq!(code, BK_OK);
                            pool.surfs[i].adopt();
                        }
                    } else if pool.live.len() < 4 * MAX {
                        let mut s = null_mut();
                        assert_eq!(bk_particle_set_new(b.get() as u32, &mut s), BK_OK);
                        pool.add(Kind::Particles, s as usize);
                    }
                }
                // ---- time zones (folder watches are only given dead handles here: browse_ffi_calls makes some)
                23 => {
                    if pool.live.len() < 4 * MAX {
                        let mut z = null_mut();
                        let o = (b.i() as i32).saturating_mul(1000);
                        let code = bk_time_zone_fixed(o, &mut z);
                        assert_eq!(code == BK_OK, o.unsigned_abs() <= 26 * 3600);
                        if code == BK_OK {
                            let mut t = platform::LocalTime::default();
                            assert_eq!(bk_time_zone_at(z, b.i() as i64 * 100_000, &mut t), BK_OK);
                            assert_eq!(t.utc_offset, o);
                            pool.add(Kind::Zone, z as usize);
                        }
                    }
                }
                // ---- frees, and handles that are not live
                19 => {
                    if pool.live.is_empty() {
                        continue;
                    }
                    let (k, h) = pool.live[b.get() as usize % pool.live.len()];
                    pool.drop_one(k, h);
                }
                20 => {
                    // A freed handle, of any kind, given to its own kind's calls and freed again.
                    if pool.dead.is_empty() {
                        continue;
                    }
                    let (k, h) = pool.dead[b.get() as usize % pool.dead.len()];
                    assert_eq!(poke(k, h), BK_ERR_HANDLE, "a freed {k:?}");
                    assert_eq!(free(k, h), BK_ERR_HANDLE, "a {k:?} freed twice");
                }
                21 => {
                    // A live handle given as another kind: refused, and the handle stays live.
                    let mut all: Vec<(Kind, usize)> = pool.live.clone();
                    all.extend(pool.surfs.iter().map(|s| (Kind::Surface, s.h as usize)));
                    if all.is_empty() {
                        continue;
                    }
                    let (k, h) = all[b.get() as usize % all.len()];
                    let other = KINDS[b.get() as usize % KINDS.len()];
                    if other != k {
                        assert_eq!(poke(other, h), BK_ERR_HANDLE, "a {k:?} given as a {other:?}");
                        assert_eq!(free(other, h), BK_ERR_HANDLE, "a {k:?} freed as a {other:?}");
                    }
                    assert_ne!(poke(k, h), BK_ERR_HANDLE, "a {k:?} still live");
                }
                22 => {
                    // Made-up handles and null.
                    let k = KINDS[b.get() as usize % KINDS.len()];
                    let fake = (1usize << 40) + b.get() as usize;
                    assert_eq!(poke(k, fake), BK_ERR_HANDLE, "a made-up {k:?}");
                    assert_eq!(free(k, 0), BK_OK, "freeing null");
                    let code = poke(k, 0);
                    assert!(code == BK_ERR_NULL || code == BK_ERR_HANDLE, "a null {k:?} gave {code}");
                }
                _ => {
                    // Displays: never opened, so every handle given is not a live display.
                    let pick = b.get() % 4;
                    let h = match pick {
                        0 => 0,
                        1 => (1usize << 40) + b.get() as usize,
                        2 => pool.dead.first().map_or(1usize << 41, |&(_, h)| h),
                        _ => pool.surfs.first().map_or(1usize << 42, |s| s.h as usize),
                    };
                    displays(h);
                    // Names of gamepad controls: any number, any room for them.
                    let (i, cap) = (b.i(), b.get() as usize % 24);
                    let (mut buf, mut n) = ([0xAAu8; 24], 0usize);
                    let code = bk_gamepad_button_name(i, buf.as_mut_ptr(), cap, &mut n);
                    match gamepad::button_name(i) {
                        Some(s) => {
                            assert_eq!((code, n), (BK_OK, s.len()));
                            assert_eq!(buf[..n.min(cap)], s.as_bytes()[..n.min(cap)]);
                        }
                        None => assert_eq!((code, n), (BK_ERR_INVALID, 0)),
                    }
                    assert!(buf[cap..].iter().all(|&x| x == 0xAA), "written past the room given");
                    assert_eq!(bk_gamepad_axis_name(i, null_mut(), 0, null_mut()) == BK_OK, (0..6).contains(&i));
                }
            }
        }
    }
    // Free what is left (layouts and colliders first: they were made from the others, but hold no references).
    unsafe {
        for s in pool.surfs.drain(..) {
            assert_eq!(bk_surface_free(s.h), BK_OK);
        }
        for (k, h) in std::mem::take(&mut pool.live) {
            assert_eq!(free(k, h), BK_OK, "freeing a live {k:?}");
        }
    }
    assert_eq!(live(), before, "live handles left (surface, font, font set, rich text, layout, timers, animation, tile layer, collider, particle set, buffer)");
});
