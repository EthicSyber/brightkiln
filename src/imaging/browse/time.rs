//! Dates as a browser shows them.

use std::time::{SystemTime, UNIX_EPOCH};

/// A time as `YYYY-MM-DD HH:MM`, `utc_offset` seconds from UTC (east positive; the app gives its local offset,
/// as the standard library knows no time zone; 0 shows UTC). Times before 1970 and far ahead are shown too
/// (proleptic Gregorian calendar).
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
    // whole seconds since 1970, rounded down
    let secs: i64 = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs().min(i64::MAX as u64 / 2) as i64,
        Err(e) => {
            let d = e.duration();
            let s = d.as_secs().min(i64::MAX as u64 / 2) as i64;
            -s - i64::from(d.subsec_nanos() > 0)
        }
    };
    let s = secs.saturating_add(utc_offset as i64);
    let (days, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, rem % 3600 / 60)
}

/// The date of a day counted from 1970-01-01 (Howard Hinnant's `civil_from_days`).
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}
