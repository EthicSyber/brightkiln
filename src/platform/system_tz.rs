//! Where the system keeps its time zones: on Unix the `TZ` variable, `/etc/localtime` and the zoneinfo folders, on
//! Windows its time zone calls, whose yearly rules are turned into [`Rule`]s here (on every system, so the tests
//! cover it).

use super::posix_tz::{Day, Dst, Offset, Rule};
use super::time_zone::{Kind, TimeZone};
use super::{days, PlatformError};

/// Windows' `SYSTEMTIME`. As a rule's date with `year` 0: weekday `day_of_week` (0 Sunday) of week `day` (5: the
/// last) of `month`, every year.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

/// Windows' `TIME_ZONE_INFORMATION`. The biases are minutes: UTC is the local time plus them.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TimeZoneInformation {
    pub bias: i32,
    pub standard_name: [u16; 32],
    pub standard_date: SystemTime,
    pub standard_bias: i32,
    pub daylight_name: [u16; 32],
    pub daylight_date: SystemTime,
    pub daylight_bias: i32,
}

/// `+01`, `-0330`: the name the time zone database gives an offset without letters of its own.
pub(super) fn offset_name(seconds: i32) -> String {
    let (sign, s) = (if seconds < 0 { '-' } else { '+' }, seconds.unsigned_abs());
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    match (m, s) {
        (0, 0) => format!("{sign}{h:02}"),
        (_, 0) => format!("{sign}{h:02}{m:02}"),
        _ => format!("{sign}{h:02}{m:02}{s:02}"),
    }
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn change(d: &SystemTime) -> Option<(Day, i32)> {
    let (m, n) = (u32::from(d.month), u32::from(d.day));
    if !(1..=12).contains(&m) || d.hour > 23 || d.minute > 59 || d.second > 59 || d.milliseconds > 999 {
        return None;
    }
    let day = if d.year == 0 {
        if !(1..=5).contains(&n) || d.day_of_week > 6 {
            return None;
        }
        Day::Month(m, n, u32::from(d.day_of_week))
    } else {
        if !(1..=31).contains(&n) {
            return None;
        }
        Day::Zero((days(d.year.into(), m, n) - days(d.year.into(), 1, 1)) as u32)
    };
    // midnight at a day's end is written 23:59:59.999
    let up = i32::from(d.milliseconds > 0);
    Some((day, i32::from(d.hour) * 3600 + i32::from(d.minute) * 60 + i32::from(d.second) + up))
}

/// One year's rule from Windows. `None` when it is not one (a bias out of range).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(super) fn windows_rule(z: &TimeZoneInformation, no_dst: bool) -> Option<Rule> {
    let offset = |more: i32, dst: bool| {
        let west = z.bias.checked_add(more).filter(|b| b.unsigned_abs() <= 26 * 60)?;
        Some(Offset { seconds: -west * 60, dst, name: offset_name(-west * 60) })
    };
    let std = offset(z.standard_bias, false)?;
    let dst = match (change(&z.daylight_date), change(&z.standard_date)) {
        (Some(start), Some(end)) if !no_dst => Some(Dst { offset: offset(z.daylight_bias, true)?, start, end }),
        _ => None,
    };
    Some(Rule { std, dst })
}

/// The years Windows is asked about; those outside follow the nearest.
#[cfg(windows)]
const YEARS: std::ops::RangeInclusive<u16> = 1970..=2050;

#[cfg(windows)]
pub(super) mod sys {
    use super::*;
    use crate::platform::time_zone::Years;

    /// Windows' `DYNAMIC_TIME_ZONE_INFORMATION`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DynamicTimeZoneInformation {
        pub zone: TimeZoneInformation,
        pub key_name: [u16; 128],
        pub dynamic_daylight_time_disabled: u8,
    }

    const TIME_ZONE_ID_INVALID: u32 = 0xffff_ffff;
    const ERROR_SUCCESS: u32 = 0;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDynamicTimeZoneInformation(out: *mut DynamicTimeZoneInformation) -> u32;
        fn GetTimeZoneInformationForYear(
            year: u16,
            zone: *const DynamicTimeZoneInformation,
            out: *mut TimeZoneInformation,
        ) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn EnumDynamicTimeZoneInformation(index: u32, out: *mut DynamicTimeZoneInformation) -> u32;
    }

    fn text(w: &[u16]) -> String {
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        String::from_utf16_lossy(&w[..end])
    }

    fn zone(d: &DynamicTimeZoneInformation) -> Option<TimeZone> {
        let off = d.dynamic_daylight_time_disabled != 0;
        let base = windows_rule(&d.zone, off)?;
        let mut years = Vec::new();
        for y in YEARS {
            // SAFETY: plain structs of integers, for which zeros are a value.
            let mut z: TimeZoneInformation = unsafe { std::mem::zeroed() };
            // SAFETY: both pointers are to live structs of the declared layout.
            let ok = unsafe { GetTimeZoneInformationForYear(y, d, &mut z) } != 0;
            let rule = ok.then(|| windows_rule(&z, off)).flatten().unwrap_or_else(|| base.clone());
            if years.last().is_none_or(|(_, r)| *r != rule) {
                years.push((i64::from(y), rule));
            }
        }
        Some(TimeZone::make(text(&d.key_name), Kind::Years(Years(years))))
    }

    pub fn local() -> Option<TimeZone> {
        // SAFETY: as above.
        let mut d: DynamicTimeZoneInformation = unsafe { std::mem::zeroed() };
        // SAFETY: the pointer is to a live struct of the declared layout.
        if unsafe { GetDynamicTimeZoneInformation(&mut d) } == TIME_ZONE_ID_INVALID {
            return None;
        }
        zone(&d)
    }

    pub fn named(name: &str) -> Result<TimeZone, PlatformError> {
        for i in 0..4096 {
            // SAFETY: as above.
            let mut d: DynamicTimeZoneInformation = unsafe { std::mem::zeroed() };
            // SAFETY: the pointer is to a live struct of the declared layout.
            if unsafe { EnumDynamicTimeZoneInformation(i, &mut d) } != ERROR_SUCCESS {
                break;
            }
            if text(&d.key_name).eq_ignore_ascii_case(name) {
                if let Some(z) = zone(&d) {
                    return Ok(z);
                }
            }
        }
        Err(PlatformError::new(crate::ErrorKind::Io, format!("Windows has no time zone {name:?}")))
    }
}

#[cfg(not(windows))]
pub(super) mod sys {
    use super::*;
    use crate::platform::tzif;
    use std::io::Read;
    use std::path::{Path, PathBuf};

    /// Where systems keep the zones, macOS's own first.
    const FOLDERS: [&str; 5] = [
        "/var/db/timezone/zoneinfo",
        "/usr/share/zoneinfo",
        "/usr/lib/zoneinfo",
        "/usr/share/lib/zoneinfo",
        "/etc/zoneinfo",
    ];
    /// Real zone files are a few KiB.
    const LARGEST: u64 = 1 << 20;

    fn read(path: &Path) -> Result<Vec<u8>, PlatformError> {
        let io = |e: std::io::Error| PlatformError::io(format!("{}: {e}", path.display()));
        // (a pipe or a device would block the reading, or never end)
        if !std::fs::metadata(path).map_err(io)?.is_file() {
            return Err(PlatformError::io(format!("{}: not a file", path.display())));
        }
        let mut b = Vec::new();
        std::fs::File::open(path).map_err(io)?.take(LARGEST + 1).read_to_end(&mut b).map_err(io)?;
        if b.len() as u64 > LARGEST {
            return Err(PlatformError::new(
                crate::ErrorKind::Limit,
                format!("{}: too large for a time zone", path.display()),
            ));
        }
        Ok(b)
    }

    fn file(name: &str, path: &Path) -> Result<TimeZone, PlatformError> {
        let t = tzif::parse(&read(path)?)
            .map_err(|e| PlatformError::new(e.kind, format!("{}: {}", path.display(), e.message)))?;
        Ok(TimeZone::make(name.to_string(), Kind::Table(t)))
    }

    /// A zone's name is a path below the folders, never out of them.
    fn is_name(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 255
            && name.split('/').all(|p| {
                !p.is_empty()
                    && !p.starts_with('.')
                    && p.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'+' | b'.'))
            })
    }

    pub fn named(name: &str) -> Result<TimeZone, PlatformError> {
        if !is_name(name) {
            return Err(PlatformError::invalid(format!("not a time zone's name: {name:?}")));
        }
        let own = std::env::var_os("TZDIR").map(PathBuf::from).filter(|p| p.is_absolute());
        for d in own.into_iter().chain(FOLDERS.iter().map(PathBuf::from)) {
            let p = d.join(name);
            if p.is_file() {
                return file(name, &p);
            }
        }
        Err(PlatformError::io(format!("this system has no time zone {name:?}")))
    }

    /// The zone's name in the path `/etc/localtime` links to.
    fn name_in(path: &Path) -> Option<String> {
        let s = path.to_str()?;
        let name = &s[s.rfind("zoneinfo/")? + 9..];
        is_name(name).then(|| name.to_string())
    }

    /// What the `TZ` variable says, as the C library reads it.
    pub(in crate::platform) fn variable(v: &str) -> Option<TimeZone> {
        let v = v.strip_prefix(':').unwrap_or(v);
        if v.is_empty() {
            return Some(TimeZone::utc());
        }
        if v.starts_with('/') {
            let p = Path::new(v);
            return file(&name_in(p).unwrap_or_default(), p).ok();
        }
        named(v).or_else(|_| TimeZone::from_posix(v)).ok()
    }

    pub fn local() -> Option<TimeZone> {
        if let Some(v) = std::env::var_os("TZ") {
            // (a TZ nobody can read is UTC, as in the C library)
            return v.to_str().and_then(variable);
        }
        let p = Path::new("/etc/localtime");
        let linked = std::fs::read_link(p).ok().and_then(|l| name_in(&l));
        let named = linked.or_else(|| {
            let s = String::from_utf8(read(Path::new("/etc/timezone")).ok()?).ok()?;
            is_name(s.trim()).then(|| s.trim().to_string())
        });
        file(&named.unwrap_or_default(), p).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::super::time_zone::Years;
    use super::*;

    fn date(month: u16, day_of_week: u16, day: u16, hour: u16) -> SystemTime {
        SystemTime { month, day_of_week, day, hour, ..SystemTime::default() }
    }

    fn info(bias: i32, start: SystemTime, end: SystemTime) -> TimeZoneInformation {
        TimeZoneInformation {
            bias,
            standard_name: [0; 32],
            standard_date: end,
            standard_bias: 0,
            daylight_name: [0; 32],
            daylight_date: start,
            daylight_bias: -60,
        }
    }

    #[test]
    fn windows_rules_are_posix_rules() {
        // Windows' "W. Europe Standard Time"
        let w = windows_rule(&info(-60, date(3, 0, 5, 2), date(10, 0, 5, 3)), false).unwrap();
        let p = Rule::parse("<+01>-1<+02>,M3.5.0,M10.5.0/3").unwrap();
        assert_eq!(w, p);
        let std = windows_rule(&info(-60, date(3, 0, 5, 2), date(10, 0, 5, 3)), true).unwrap();
        assert_eq!(std, Rule::parse("<+01>-1").unwrap());
        assert!(windows_rule(&info(-60, date(0, 0, 0, 0), date(0, 0, 0, 0)), false).unwrap().dst.is_none());
        // a day of one year, and midnight written as the day before's last millisecond
        let mut s = date(3, 0, 1, 23);
        (s.year, s.minute, s.second, s.milliseconds) = (2024, 59, 59, 999);
        let r = windows_rule(&info(0, s, date(10, 0, 5, 3)), false).unwrap();
        assert_eq!(r.dst.unwrap().start, (Day::Zero(60), 86_400));
        for (b, d) in [(i32::MIN, 1), (i32::MAX, 1), (27 * 60, 1)] {
            assert!(windows_rule(&info(b, date(3, 0, d, 2), date(10, 0, 5, 3)), false).is_none());
        }
        for bad in [date(13, 0, 1, 2), date(3, 7, 1, 2), date(3, 0, 6, 2), date(3, 0, 1, 24)] {
            assert!(windows_rule(&info(0, bad, date(10, 0, 5, 3)), false).unwrap().dst.is_none());
        }
    }

    /// The years' rules against the United States' own table.
    #[test]
    fn windows_years_against_the_database() {
        let old = windows_rule(&info(300, date(4, 0, 1, 2), date(10, 0, 5, 2)), false).unwrap();
        let new = windows_rule(&info(300, date(3, 0, 2, 2), date(11, 0, 1, 2)), false).unwrap();
        let y = Years(vec![(1987, old), (2007, new)]);
        let f = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/time_zones/America-New_York");
        let z = TimeZone::from_tzif("NY", &std::fs::read(f).unwrap()).unwrap();
        // 1987 to 2030, every 1000 s
        for t in (536_457_600..1_893_456_000).step_by(1000) {
            assert_eq!(y.at(t).seconds, z.offset_at(t), "{t}");
        }
        assert_eq!(y.at(0).seconds, -18_000);
    }

    #[test]
    fn names_of_offsets() {
        for (s, n) in [(0, "+00"), (3600, "+01"), (-12_600, "-0330"), (20_700, "+0545"), (-1_521, "-002521")] {
            assert_eq!(offset_name(s), n);
        }
    }
}
