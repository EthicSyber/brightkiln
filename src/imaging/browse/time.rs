//! Dates as a browser shows them.

use crate::platform::{civil, unix_seconds, TimeZone};
use std::time::SystemTime;

/// A time as `YYYY-MM-DD HH:MM`, `utc_offset` seconds from UTC (east positive; 0 shows UTC;
/// [`format_time_in`] goes by a time zone). Times before 1970 and far ahead are shown too (proleptic Gregorian
/// calendar).
///
/// ```
/// use brightkiln::imaging::browse::format_time;
/// use std::time::{Duration, UNIX_EPOCH};
/// let t = UNIX_EPOCH + Duration::from_secs(1_796_220_000);
/// assert_eq!(format_time(t, 0), "2026-12-02 14:00");
/// assert_eq!(format_time(t, -5 * 3600), "2026-12-02 09:00");
/// assert_eq!(format_time(UNIX_EPOCH - Duration::from_secs(1), 0), "1969-12-31 23:59");
/// ```
pub fn format_time(t: SystemTime, utc_offset: i32) -> String {
    let s = unix_seconds(t).saturating_add(utc_offset as i64);
    let (days, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, rem % 3600 / 60)
}

/// A time as `YYYY-MM-DD HH:MM` in a time zone, with the offset in force there at that time: a summer's file and
/// a winter's each show the time a clock showed (0.36).
///
/// ```
/// use brightkiln::imaging::browse::format_time_in;
/// use brightkiln::platform::TimeZone;
/// use std::time::{Duration, UNIX_EPOCH};
/// let paris = TimeZone::from_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
/// assert_eq!(format_time_in(UNIX_EPOCH + Duration::from_secs(1_796_220_000), &paris), "2026-12-02 15:00");
/// assert_eq!(format_time_in(UNIX_EPOCH + Duration::from_secs(1_782_907_200), &paris), "2026-07-01 14:00");
/// ```
pub fn format_time_in(t: SystemTime, zone: &TimeZone) -> String {
    format_time(t, zone.offset_at(unix_seconds(t)))
}
