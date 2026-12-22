#![no_main]
//! The option texts of 0.36 1c2b: blit, tile body and window options a browser's options (0.36 4a1)
//! and the editor's places list. Reading never
//! panics; options that read write back to text that reads to the same options (window options also pass
//! `validate`); and C's `_from_text` accepts exactly what Rust does, giving the same options. The first byte picks
//! the kind.
use brightkiln::imaging::browse::{places_from_text, places_to_text, BrowserOptions};
use brightkiln::window_size::WindowOptions;
use brightkiln::{
    bk_blit_options_from_text, bk_tile_body_options_from_text, bk_window_options, bk_window_options_from_text,
    BkTileBodyOptions, BlitOptions, CBlitOptions, TileBodyOptions, BK_OK,
};
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;

fuzz_target!(|input: &[u8]| {
    let Some((&first, data)) = input.split_first() else { return };
    let Ok(text) = std::str::from_utf8(data) else { return };
    let (p, n) = (text.as_ptr() as *const c_char, text.len());
    match first % 5 {
        0 => {
            let mut c = CBlitOptions::default();
            let code = unsafe { bk_blit_options_from_text(p, n, &mut c) };
            let Ok(o) = BlitOptions::from_text(text) else {
                assert_ne!(code, BK_OK, "C accepts what Rust refuses");
                return;
            };
            assert_eq!(code, BK_OK, "C refuses what Rust accepts");
            let t = o.to_text().expect("options read write back");
            assert_eq!(BlitOptions::from_text(&t), Ok(o));
            assert_eq!((c.scale_x, c.scale_y, c.angle, c.alpha), (o.scale.0, o.scale.1, o.angle, o.alpha));
        }
        1 => {
            let mut c = BkTileBodyOptions::default();
            let code = unsafe { bk_tile_body_options_from_text(p, n, &mut c) };
            let Ok(o) = TileBodyOptions::from_text(text) else {
                assert_ne!(code, BK_OK, "C accepts what Rust refuses");
                return;
            };
            assert_eq!(code, BK_OK, "C refuses what Rust accepts");
            assert_eq!(
                (c.layer, c.mask, c.friction, c.restitution, c.user_data),
                (o.layer, o.mask, o.friction, o.restitution, o.user_data)
            );
            let t = o.to_text().expect("options read write back");
            assert_eq!(TileBodyOptions::from_text(&t), Ok(o));
        }
        2 => {
            let mut c = bk_window_options(1, 1);
            let code = unsafe { bk_window_options_from_text(p, n, &mut c) };
            let Ok(o) = WindowOptions::from_text(text) else {
                assert_ne!(code, BK_OK, "C accepts what Rust refuses");
                return;
            };
            assert_eq!(code, BK_OK, "C refuses what Rust accepts");
            assert_eq!(c, o);
            assert!(o.validate().is_ok());
            let t = o.to_text().expect("options read write back");
            assert_eq!(WindowOptions::from_text(&t), Ok(o));
        }
        3 => {
            let Ok(o) = BrowserOptions::from_text(text) else { return };
            assert!(o.utc_offset.is_none_or(|s| s.unsigned_abs() <= 26 * 3600));
            let t = o.to_text().expect("options read write back");
            let again = BrowserOptions::from_text(&t).expect("written options read");
            assert_eq!((again.utc_offset, again.to_text().as_ref()), (o.utc_offset, Ok(&t)));
        }
        _ => {
            let Ok(places) = places_from_text(text) else { return };
            let t = places_to_text(&places).expect("places read write back");
            assert_eq!(places_from_text(&t).expect("written places read"), places);
        }
    }
});
