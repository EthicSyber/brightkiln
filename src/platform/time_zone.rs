//! [`TimeZone`]: a place's offsets from UTC, now and at any other time.

use super::posix_tz::{Offset, Rule, MAX_OFFSET};
use super::system_tz::{offset_name, sys};
use super::tzif::{self, Table};
use super::{civil, PlatformError};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Windows' rules: each from its first year on, the first one before it too. Never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Years(pub Vec<(i64, Rule)>);

impl Years {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn at(&self, t: i64) -> &Offset {
        let of = |y: i64| &self.0[self.0.partition_point(|r| r.0 <= y).saturating_sub(1)].1;
        let year = |shift: i32| civil(t.saturating_add(shift.into()).div_euclid(86_400)).0;
        // the year is the zone's own, whose offset is the year's
        of(year(of(year(0)).std.seconds)).at(t)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Rule(Rule),
    Table(Table),
    #[cfg_attr(not(windows), allow(dead_code))]
    Years(Years),
}

/// A time as a clock in some zone shows it ([`TimeZone::at`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LocalTime {
    /// The year (proleptic Gregorian calendar; 0 is 1 BC).
    pub year: i64,
    /// The month, 1 to 12.
    pub month: u32,
    /// The day of the month, 1 to 31.
    pub day: u32,
    /// The hour, 0 to 23.
    pub hour: u32,
    /// The minute, 0 to 59.
    pub minute: u32,
    /// The second, 0 to 59.
    pub second: u32,
    /// The weekday, 0 (Sunday) to 6.
    pub weekday: u32,
    /// The zone's offset from UTC at that time, in seconds (east positive).
    pub utc_offset: i32,
    /// 1 while daylight saving time is in force, else 0.
    pub dst: u32,
}

/// A time zone: which offset from UTC is in force when, daylight saving time and changes of the past included.
///
/// [`TimeZone::local`] is the system's (or the `TZ` variable's), read as it is at the call: a program that keeps it
/// asks again to see the user change it. Copies are cheap (shared).
///
/// ```
/// use brightkiln::platform::TimeZone;
///
/// let paris = TimeZone::from_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
/// let (winter, summer) = (1_767_268_800, 1_782_907_200);              // noon UTC on 2026-01-01 and 2026-07-01
/// assert_eq!((paris.offset_at(winter), paris.offset_at(summer)), (3600, 7200));
/// assert_eq!((paris.abbreviation_at(winter), paris.abbreviation_at(summer)), ("CET", "CEST"));
/// let t = paris.at(summer);
/// assert_eq!((t.year, t.month, t.day, t.hour, t.dst), (2026, 7, 1, 14, 1));
///
/// let here = TimeZone::local();                                        // UTC where the system does not say
/// println!("{}: {} s from UTC", here.name(), here.offset_at(winter));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeZone(Arc<(String, Kind)>);

impl TimeZone {
    pub(super) fn make(name: String, kind: Kind) -> TimeZone {
        TimeZone(Arc::new((name, kind)))
    }

    /// UTC.
    pub fn utc() -> TimeZone {
        let std = Offset { seconds: 0, dst: false, name: "UTC".into() };
        TimeZone::make("UTC".into(), Kind::Rule(Rule { std, dst: None }))
    }

    /// The same offset at all times, in seconds (east positive, at most 26 hours either way).
    pub fn fixed(utc_offset: i32) -> Result<TimeZone, PlatformError> {
        if utc_offset.unsigned_abs() > MAX_OFFSET as u32 {
            return Err(PlatformError::invalid("a UTC offset is within 26 hours"));
        }
        let name = offset_name(utc_offset);
        let std = Offset { seconds: utc_offset, dst: false, name: name.clone() };
        Ok(TimeZone::make(name, Kind::Rule(Rule { std, dst: None })))
    }

    /// The system's time zone: on macOS and Linux what the `TZ` variable says, else `/etc/localtime`; on Windows the
    /// one in its settings. UTC when the system does not say, or what it says cannot be read.
    pub fn local() -> TimeZone {
        sys::local().unwrap_or_else(TimeZone::utc)
    }

    /// A zone of the system's by its name: on macOS and Linux the time zone database's (`"Europe/Paris"`), on
    /// Windows its own (`"W. Europe Standard Time"`). An error of kind [`Io`](crate::ErrorKind::Io) when the system
    /// has none of that name.
    pub fn named(name: &str) -> Result<TimeZone, PlatformError> {
        if name == "UTC" {
            return Ok(TimeZone::utc());
        }
        sys::named(name)
    }

    /// A zone from a time zone file's bytes (TZif, RFC 9636, versions 1 to 4), under a name of your choice.
    pub fn from_tzif(name: &str, bytes: &[u8]) -> Result<TimeZone, PlatformError> {
        Ok(TimeZone::make(name.to_string(), Kind::Table(tzif::parse(bytes)?)))
    }

    /// A zone from the POSIX `TZ` text, such as `"EST5EDT,M3.2.0,M11.1.0"` (an offset there counts west of
    /// Greenwich). Its name is the text.
    pub fn from_posix(text: &str) -> Result<TimeZone, PlatformError> {
        Ok(TimeZone::make(text.to_string(), Kind::Rule(Rule::parse(text)?)))
    }

    /// The zone's name (`"Europe/Paris"`); empty when the system gives its zone without one.
    pub fn name(&self) -> &str {
        &self.0 .0
    }

    fn offset(&self, t: i64) -> &Offset {
        match &self.0 .1 {
            Kind::Rule(r) => r.at(t),
            Kind::Table(z) => z.at(t),
            Kind::Years(y) => y.at(t),
        }
    }

    /// The offset from UTC in force at a time (seconds from 1970), in seconds, east positive.
    pub fn offset_at(&self, unix: i64) -> i32 {
        self.offset(unix).seconds
    }

    /// The zone's short name at a time: `"CET"` or `"CEST"`; `"+01"` where it has no letters (all of Windows').
    pub fn abbreviation_at(&self, unix: i64) -> &str {
        &self.offset(unix).name
    }

    /// The date and time a clock there shows at a time (seconds from 1970, negative before).
    pub fn at(&self, unix: i64) -> LocalTime {
        let o = self.offset(unix);
        let s = unix.saturating_add(o.seconds.into());
        let (day, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400) as u32);
        let (year, month, d) = civil(day);
        LocalTime {
            year,
            month,
            day: d,
            hour: rem / 3600,
            minute: rem % 3600 / 60,
            second: rem % 60,
            weekday: (day + 4).rem_euclid(7) as u32,
            utc_offset: o.seconds,
            dst: o.dst.into(),
        }
    }

    /// [`TimeZone::at`] for a system time (its fraction of a second dropped, as a clock does).
    pub fn at_system(&self, t: SystemTime) -> LocalTime {
        self.at(unix_seconds(t))
    }
}

/// Whole seconds from 1970, rounded down.
pub(crate) fn unix_seconds(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs().min(i64::MAX as u64 / 2) as i64,
        Err(e) => {
            let d = e.duration();
            -(d.as_secs().min(i64::MAX as u64 / 2) as i64) - i64::from(d.subsec_nanos() > 0)
        }
    }
}
