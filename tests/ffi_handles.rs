//! The game layer's C objects as checked handles (0.36 1c1): every constructor gives a status and its handle through
//! an `out_*` pointer, a freed or made-up handle is `BK_ERR_HANDLE` (never undefined behaviour), `_free` returns a
//! status, `*_live_handles` counts, and byte buffers are checked when given back. Also: two threads drawing two
//! surfaces onto each other do not deadlock, and a free racing a draw on another thread is safe.

use brightkiln::*;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

/// Live-handle counts are process-wide: every test here that makes or counts handles runs one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn message() -> String {
    let mut buf = vec![0u8; 1024];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

fn fails(code: i32, want: i32, has: &str) {
    assert_eq!(code, want, "{}", message());
    let m = message();
    assert!(m.contains(has), "{m:?} lacks {has:?}");
}

/// A handle number no object has.
const DEAD: usize = 1 << 40;

fn surface(w: u32, h: u32) -> *mut Surface {
    let mut s = null_mut();
    ok(unsafe { bk_surface_new(w, h, &mut s) });
    assert!(!s.is_null());
    s
}

#[test]
fn surfaces_are_made_through_out_pointers_with_a_reason_when_they_cannot_be() {
    let _g = serial();
    unsafe {
        let before = bk_surface_live_handles();
        let s = surface(8, 4);
        assert_eq!(bk_surface_live_handles(), before + 1);
        assert_eq!((bk_surface_width(s), bk_surface_height(s)), (8, 4));
        fails(bk_surface_new(4, 4, null_mut()), BK_ERR_NULL, "out_surface");
        let mut p = null_mut();
        fails(bk_surface_new(u32::MAX, u32::MAX, &mut p), BK_ERR_INVALID, "too large");
        assert!(p.is_null(), "nothing given on failure");
        fails(bk_surface_from_rgba(2, 2, [0u8; 15].as_ptr(), 15, &mut p), BK_ERR_INVALID, "15 bytes");
        fails(bk_surface_from_rgba(2, 2, null(), 16, &mut p), BK_ERR_NULL, "data");
        fails(bk_surface_load([1u8, 2, 3].as_ptr(), 3, &mut p), BK_ERR_DECODE, "");
        assert!(p.is_null());
        // From RGBA and from PNG bytes.
        let px: Vec<u8> = (0..16).map(|i| i as u8 * 16).collect();
        ok(bk_surface_from_rgba(2, 2, px.as_ptr(), px.len(), &mut p));
        let (mut png, mut n) = (null_mut(), 0usize);
        ok(bk_surface_encode_png(p, &mut png, &mut n));
        let mut q = null_mut();
        ok(bk_surface_load(png, n, &mut q));
        assert_eq!(std::slice::from_raw_parts(bk_surface_pixels(q), 16), &px[..]);
        ok(bk_buffer_free(png, n));
        for h in [s, p, q] {
            ok(bk_surface_free(h));
        }
        assert_eq!(bk_surface_live_handles(), before);
    }
}

#[test]
fn freed_and_made_up_surfaces_are_refused() {
    let _g = serial();
    unsafe {
        let (a, b) = (surface(4, 4), surface(4, 4));
        ok(bk_surface_free(b));
        fails(bk_surface_free(b), BK_ERR_HANDLE, "not a live surface handle");
        fails(bk_surface_fill(b, 0), BK_ERR_HANDLE, "surface");
        fails(bk_blit(a, b, 0, 0), BK_ERR_HANDLE, "surface");
        fails(bk_blit(b, a, 0, 0), BK_ERR_HANDLE, "surface");
        fails(bk_draw_rect(DEAD as *mut Surface, 0, 0, 1, 1, 0), BK_ERR_HANDLE, "surface");
        assert_eq!((bk_surface_width(b), bk_surface_height(b)), (0, 0));
        assert!(bk_surface_pixels(b).is_null());
        ok(bk_surface_free(null_mut()));
        // A handle of another kind is not a surface.
        let mut f = null_mut();
        ok(bk_font_builtin(&mut f));
        fails(bk_surface_fill(f as *mut Surface, 0), BK_ERR_HANDLE, "surface");
        fails(bk_font_draw(a as *mut Font, a, b"x".as_ptr() as _, 1, 0, 0, 12.0, 0), BK_ERR_HANDLE, "font");
        // Drawing a surface onto itself.
        fails(bk_blit(a, a, 0, 0), BK_ERR_INVALID, "itself");
        fails(bk_surface_blit_ex(a, a, 0.0, 0.0, null()), BK_ERR_INVALID, "itself");
        ok(bk_font_free(f));
        fails(bk_font_free(f), BK_ERR_HANDLE, "font");
        ok(bk_surface_free(a));
    }
}

#[test]
fn fonts_animations_and_timers_are_checked_handles() {
    let _g = serial();
    unsafe {
        let (fonts, anims) = (bk_font_live_handles(), bk_animation_live_handles());
        let mut f = null_mut();
        fails(bk_font_load([1u8, 2, 3].as_ptr(), 3, &mut f), BK_ERR_DECODE, "");
        let mut len = 0;
        let data = bk_font_builtin_data(&mut len);
        ok(bk_font_load(data, len, &mut f));
        assert_eq!(bk_font_live_handles(), fonts + 1);
        let (mut w, mut h) = (0, 0);
        ok(bk_font_measure(f, b"Hi".as_ptr() as _, 2, 16.0, &mut w, &mut h));
        assert!(w > 0 && h > 0);
        ok(bk_font_free(f));
        fails(bk_font_measure(f, b"Hi".as_ptr() as _, 2, 16.0, &mut w, &mut h), BK_ERR_HANDLE, "font");

        let (frames, times) = ([3u32, 4], [0.25f64, 0.5]);
        let mut a = null_mut();
        fails(bk_animation_new(frames.as_ptr(), times.as_ptr(), 0, BK_ANIM_LOOP, &mut a), BK_ERR_INVALID, "one frame");
        fails(bk_animation_new(null(), times.as_ptr(), 2, BK_ANIM_LOOP, &mut a), BK_ERR_NULL, "null");
        fails(bk_animation_new(frames.as_ptr(), times.as_ptr(), 2, 9, &mut a), BK_ERR_INVALID, "playback");
        assert!(a.is_null());
        ok(bk_animation_new(frames.as_ptr(), times.as_ptr(), 2, BK_ANIM_LOOP, &mut a));
        ok(bk_animation_update(a, 0.3));
        let (mut t, mut fr, mut st) = (0.0, 0u32, 0usize);
        ok(bk_animation_time(a, &mut t));
        ok(bk_animation_frame(a, &mut fr));
        ok(bk_animation_step(a, &mut st));
        assert_eq!((t, fr, st), (0.3, 4, 1));
        fails(bk_animation_frame(a, null_mut()), BK_ERR_NULL, "output");
        assert_eq!(bk_animation_live_handles(), anims + 1);
        ok(bk_animation_free(a));
        fails(bk_animation_frame(a, &mut fr), BK_ERR_HANDLE, "animation");
        fails(bk_animation_free(a), BK_ERR_HANDLE, "animation");
        assert_eq!(bk_animation_finished(a), 0);
        assert_eq!(bk_animation_live_handles(), anims);

        let timers = bk_timers_live_handles();
        let mut tm = null_mut();
        ok(bk_timers_new(1, &mut tm));
        let mut id = 0;
        ok(bk_timers_add(tm, 10, 0, &mut id));
        ok(bk_timers_advance(tm, 10));
        let mut due = [0u32; 4];
        assert_eq!(bk_timers_poll(tm, due.as_mut_ptr(), 4), 1);
        assert_eq!(bk_timers_live_handles(), timers + 1);
        ok(bk_timers_free(tm));
        fails(bk_timers_add(tm, 1, 0, &mut id), BK_ERR_HANDLE, "timer");
        assert_eq!(bk_timers_poll(tm, due.as_mut_ptr(), 4), 0);
        assert_eq!(bk_timers_next_due(tm), BK_ERR_HANDLE as i64);
        fails(bk_timers_free(tm), BK_ERR_HANDLE, "timer");
        assert_eq!(bk_timers_live_handles(), timers);
    }
}

#[test]
fn the_text_engines_frees_give_a_status() {
    let _g = serial();
    unsafe {
        let (sets, rich, layouts) = (bk_font_set_live_handles(), bk_rich_text_live_handles(), bk_layout_live_handles());
        let mut set = null_mut();
        ok(bk_font_set_new(&mut set));
        let mut r = null_mut();
        ok(bk_rich_text_new(b"Hi".as_ptr() as _, 2, null(), 0, &mut r));
        let mut l = null_mut();
        ok(bk_font_set_layout(set, r, null(), 0, &mut l));
        assert_eq!(
            (bk_font_set_live_handles(), bk_rich_text_live_handles(), bk_layout_live_handles()),
            (sets + 1, rich + 1, layouts + 1)
        );
        let s = surface(32, 16);
        ok(bk_layout_draw(l, s, 0, 0));
        fails(bk_layout_draw(l, DEAD as *mut Surface, 0, 0), BK_ERR_HANDLE, "surface");
        ok(bk_layout_free(l));
        fails(bk_layout_free(l), BK_ERR_HANDLE, "layout");
        ok(bk_rich_text_free(r));
        fails(bk_rich_text_free(r), BK_ERR_HANDLE, "rich text");
        ok(bk_font_set_free(set));
        fails(bk_font_set_free(set), BK_ERR_HANDLE, "font set");
        ok(bk_font_set_free(null_mut()));
        ok(bk_surface_free(s));
        assert_eq!(
            (bk_font_set_live_handles(), bk_rich_text_live_handles(), bk_layout_live_handles()),
            (sets, rich, layouts)
        );
    }
}

#[test]
fn buffers_are_checked_when_given_back() {
    let _g = serial();
    unsafe {
        let before = bk_buffer_live_handles();
        let s = surface(3, 2);
        let (mut a, mut n) = (null_mut(), 0usize);
        ok(bk_surface_encode_png(s, &mut a, &mut n));
        assert_eq!(bk_buffer_live_handles(), before + 1);
        fails(bk_buffer_free(a, n + 1), BK_ERR_INVALID, "bytes long");
        let mut mine = [0u8; 8];
        fails(bk_buffer_free(mine.as_mut_ptr(), 8), BK_ERR_HANDLE, "handed out");
        ok(bk_buffer_free(a, n));
        fails(bk_buffer_free(a, n), BK_ERR_HANDLE, "freed already");
        ok(bk_buffer_free(null_mut(), 0));
        assert_eq!(bk_buffer_live_handles(), before);
        // An empty buffer is a non-null pointer with length 0, and freeing it is fine.
        let (mut e, mut en) = (null_mut(), 9usize);
        let empty_block = [0x01u8, 0x00, 0x00, 0xff, 0xff]; // one stored block of no bytes
        ok(bk_inflate(empty_block.as_ptr(), 5, BK_COMPRESS_RAW, 0, &mut e, &mut en));
        assert_eq!(en, 0);
        assert!(!e.is_null());
        ok(bk_buffer_free(e, 0));
        ok(bk_surface_free(s));
    }
}

#[test]
fn two_threads_drawing_two_surfaces_onto_each_other_do_not_deadlock() {
    let _g = serial(); // they make surfaces: keep them out of the other tests' counts
    let (a, b) = (surface(64, 64) as usize, surface(64, 64) as usize);
    let go = |dst: usize, src: usize| {
        std::thread::spawn(move || {
            for i in 0..20_000 {
                let r = unsafe { bk_blit(dst as *mut Surface, src as *const Surface, i % 50, i % 40) };
                assert_eq!(r, BK_OK);
            }
        })
    };
    let (t1, t2) = (go(a, b), go(b, a));
    t1.join().unwrap();
    t2.join().unwrap();
    unsafe {
        ok(bk_surface_free(a as *mut Surface));
        ok(bk_surface_free(b as *mut Surface));
    }
}

#[test]
fn a_free_racing_draws_on_another_thread_is_safe() {
    let _g = serial(); // they make surfaces: keep them out of the other tests' counts
    for _ in 0..50 {
        let s = surface(256, 256) as usize;
        let t = std::thread::spawn(move || {
            let mut done = 0;
            loop {
                match unsafe { bk_draw_rect(s as *mut Surface, 0, 0, 256, 256, 0xff00_00ff) } {
                    BK_OK => done += 1,
                    BK_ERR_HANDLE => return done,
                    e => panic!("unexpected {e}"),
                }
            }
        });
        std::thread::sleep(std::time::Duration::from_micros(200));
        unsafe { ok(bk_surface_free(s as *mut Surface)) };
        t.join().unwrap();
    }
}
