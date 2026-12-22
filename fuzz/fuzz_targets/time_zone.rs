#![no_main]
//! Time zone files and POSIX `TZ` text (0.36 4a1). The first byte picks which, eight bytes a time; reading never
//! panics, an offset is within 26 hours at every time, a clock's fields are in their ranges and go back to the time
//! they came from, and C says what Rust says (a refusal in both).
use brightkiln::platform::{LocalTime, TimeZone};
use brightkiln::{
    bk_time_zone_at, bk_time_zone_free, bk_time_zone_from_posix, bk_time_zone_from_tzif, bk_time_zone_live_handles, BK_OK,
};
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;

fn check(z: &TimeZone, t: i64) {
    let l = z.at(t);
    assert!(l.utc_offset.unsigned_abs() <= 26 * 3600);
    assert_eq!((l.utc_offset, z.abbreviation_at(t).len() <= 32), (z.offset_at(t), true));
    assert!((1..=12).contains(&l.month) && (1..=31).contains(&l.day) && l.weekday < 7);
    assert!(l.hour < 24 && l.minute < 60 && l.second < 60 && l.dst < 2);
    // the seconds of the day go back (the date's own arithmetic is checked by the unit tests)
    let day = i64::from(l.hour * 3600 + l.minute * 60 + l.second);
    assert_eq!(t.saturating_add(l.utc_offset.into()).rem_euclid(86_400), day);
}

fuzz_target!(|input: &[u8]| {
    if input.len() < 9 {
        return;
    }
    let (head, data) = input.split_at(9);
    let t = i64::from_le_bytes(head[1..].try_into().unwrap());
    let mut h = std::ptr::null_mut();
    let (zone, code) = if head[0] % 2 == 0 {
        let c = unsafe { bk_time_zone_from_tzif(std::ptr::null(), 0, data.as_ptr(), data.len(), &mut h) };
        (TimeZone::from_tzif("", data).ok(), c)
    } else {
        let Ok(s) = std::str::from_utf8(data) else { return };
        let c = unsafe { bk_time_zone_from_posix(s.as_ptr() as *const c_char, s.len(), &mut h) };
        (TimeZone::from_posix(s).ok(), c)
    };
    assert_eq!(zone.is_some(), code == BK_OK);
    let Some(z) = zone else { return };
    // near the time given, over a few years around now, and at the ends
    for k in -3..=3 {
        check(&z, t.saturating_add(k * 5_000_000));
        check(&z, 1_796_000_000 + (t >> 32) + k * 5_000_000);
    }
    check(&z, i64::MIN);
    check(&z, i64::MAX);
    let mut l = LocalTime::default();
    assert_eq!(unsafe { bk_time_zone_at(h, t, &mut l) }, BK_OK);
    assert_eq!(l, z.at(t));
    assert_eq!(unsafe { bk_time_zone_free(h) }, BK_OK);
    assert_eq!(bk_time_zone_live_handles(), 0);
});
