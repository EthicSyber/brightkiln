//! Time zones (0.36): files of the time zone database read as Python's reader reads them
//! (scripts/make_time_zone_fixtures.py), POSIX rules, damaged input, the system's own zone, and the C API.

use brightkiln::platform::TimeZone;
use brightkiln::*;
use std::path::PathBuf;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/assets/time_zones")
}

fn file(name: &str) -> Vec<u8> {
    std::fs::read(folder().join(name.replace('/', "-"))).unwrap()
}

#[test]
fn zone_files_read_as_python_reads_them() {
    let text = std::fs::read_to_string(folder().join("expected.txt")).unwrap();
    let mut zones = std::collections::HashMap::new();
    for l in text.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        let z = zones.entry(f[0]).or_insert_with(|| TimeZone::from_tzif(f[0], &file(f[0])).unwrap());
        let t: i64 = f[1].parse().unwrap();
        let got = z.at(t);
        assert_eq!((got.utc_offset.to_string().as_str(), z.abbreviation_at(t)), (f[2], f[4]), "{l}");
        assert_eq!(got.dst.to_string(), f[3], "{l}");
    }
    assert_eq!(zones.len(), 9);
}

#[test]
fn posix_rules() {
    let z = |s: &str| TimeZone::from_posix(s).unwrap_or_else(|e| panic!("{s}: {e}"));
    let off = |s: &str, t: i64| z(s).offset_at(t);
    assert_eq!(off("UTC0", 0), 0);
    assert_eq!(off("<+0330>-3:30", 0), 12_600);
    assert_eq!(off("XXX-24:59:59", 0), 89_999);
    // 2026's changes in Paris: 29 March and 25 October, 01:00 UTC
    let paris = "CET-1CEST,M3.5.0,M10.5.0/3";
    for (t, want) in [(1_774_745_999, 3600), (1_774_746_000, 7200), (1_792_889_999, 7200), (1_792_890_000, 3600)] {
        assert_eq!(off(paris, t), want, "{t}");
    }
    // the southern summer spans New Year
    let sydney = "AEST-10AEDT,M10.1.0,M4.1.0/3";
    assert_eq!((off(sydney, 1_767_225_600), off(sydney, 1_782_907_200)), (39_600, 36_000));
    // summer time all year (RFC 9636's example), each year's end meeting the next one's start
    for t in (1_767_000_000..1_800_000_000).step_by(3600) {
        assert_eq!(off("XXX3EDT4,0/0,J365/23", t), -14_400);
    }
    // no rule: the United States' own
    assert_eq!(off("EST5EDT", 1_773_039_600), -14_400); // 2026-03-09
                                                        // the days of a leap year: J60 is always 1 March, 59 is 29 February
    let first = |s: &str| (1_704_067_200..1_735_689_600).step_by(3600).find(|&t| z(s).at(t).dst == 1).unwrap();
    assert_eq!(first("AAA0BBB,J60/0,J300"), 1_709_251_200);
    assert_eq!(first("AAA0BBB,59/0,J300"), 1_709_164_800);
    for bad in [
        "",
        "A",
        "AB3",
        "UTC",
        "UTC25",
        "UTC0X",
        "CET-1CEST,M3.5.0",
        "CET-1CEST,M13.1.0,M1.1.0",
        "CET-1CEST,M3.6.0,M1.1.0",
        "CET-1CEST,M3.0.0,M1.1.0",
        "CET-1CEST,M3.1.7,M1.1.0",
        "CET-1CEST,J0,J5",
        "CET-1CEST,366,J5",
        "<+03-3",
        "CET-1:60",
        "CET-1CEST,M3.5.0/168,M10.5.0",
        "CET-1CEST,M3.5.0,M10.5.0,",
        "CÉT-1",
        "CET-99999999999",
        "CET-1CEST,J1/2:3:4:5,J2",
    ] {
        assert!(TimeZone::from_posix(bad).is_err(), "{bad}");
    }
}

#[test]
fn clocks() {
    let t = TimeZone::utc().at(951_782_400);
    assert_eq!((t.year, t.month, t.day, t.hour, t.weekday), (2000, 2, 29, 0, 2));
    let t = TimeZone::fixed(-3600).unwrap().at(0);
    assert_eq!((t.year, t.month, t.day, t.hour, t.minute, t.second, t.weekday), (1969, 12, 31, 23, 0, 0, 3));
    for t in [i64::MIN, i64::MAX, i64::MIN / 2, -1, 0] {
        for z in [TimeZone::utc(), TimeZone::from_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()] {
            let _ = (z.at(t), z.abbreviation_at(t));
        }
    }
    assert_eq!(TimeZone::fixed(5 * 3600 + 1800).unwrap().name(), "+0530");
    assert!(TimeZone::fixed(26 * 3600 + 1).is_err() && TimeZone::fixed(i32::MIN).is_err());
}

#[test]
fn damaged_files_are_refused() {
    let b = file("Europe/Paris");
    for n in 0..b.len() {
        assert!(TimeZone::from_tzif("x", &b[..n]).is_err(), "cut to {n}");
    }
    let mut rng = 1u32;
    for _ in 0..20_000 {
        let mut c = b.clone();
        for _ in 0..3 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = (rng >> 8) as usize % c.len();
            c[at] = rng as u8;
        }
        if let Ok(z) = TimeZone::from_tzif("x", &c) {
            for t in [i64::MIN, -1_500_000_000, 0, 1_800_000_000, i64::MAX] {
                assert!(z.offset_at(t).abs() <= 26 * 3600);
            }
        }
    }
    // counts that would need more memory than there is
    let mut c = b.clone();
    c[20..44].fill(0xff);
    assert!(TimeZone::from_tzif("x", &c).is_err());
}

/// A version 2 file counting leap seconds: one change, after two of them.
#[test]
fn leap_seconds_are_taken_off() {
    let head = |v: u8, n: [u32; 6]| {
        let mut b = b"TZif".to_vec();
        b.push(v);
        b.extend([0; 15]);
        n.iter().for_each(|n| b.extend(n.to_be_bytes()));
        b
    };
    let mut b = head(b'2', [0, 0, 0, 0, 1, 4]);
    b.extend([0, 0, 0, 0, 0, 0]);
    b.extend(b"UTC\0");
    b.extend(head(b'2', [0, 0, 2, 1, 2, 8]));
    b.extend(1_000_002i64.to_be_bytes());
    b.push(1);
    b.extend([0, 0, 0, 0, 0, 0, 0, 0, 14, 16, 0, 4]);
    b.extend(b"AAA\0BBB\0");
    for (t, n) in [(100i64, 1i32), (200, 2)] {
        b.extend(t.to_be_bytes());
        b.extend(n.to_be_bytes());
    }
    b.extend(b"\n\n");
    let z = TimeZone::from_tzif("x", &b).unwrap();
    assert_eq!((z.offset_at(999_999), z.offset_at(1_000_000)), (0, 3600));
}

/// Times before a zone's first change have its first standard time, also in a file of an older system (AlmaLinux 8's
/// EST5EDT) whose first offset is the summer time of that change; the first offset where there is no standard time.
#[test]
fn before_the_first_change() {
    let zone = |types: [(i32, u8); 2]| {
        let mut b = b"TZif\0".to_vec();
        b.extend([0; 15]);
        [0u32, 0, 0, 2, 2, 8].iter().for_each(|n| b.extend(n.to_be_bytes()));
        [1000i32, 2000].iter().for_each(|t| b.extend(t.to_be_bytes()));
        b.extend([0, 1]); // which offset each change starts
        for (i, (seconds, dst)) in types.into_iter().enumerate() {
            b.extend(seconds.to_be_bytes());
            b.extend([dst, 4 * i as u8]);
        }
        b.extend(b"AAA\0BBB\0");
        let z = TimeZone::from_tzif("x", &b).unwrap();
        [i64::MIN, 999, 1000, 1999, 2000].map(|t| z.offset_at(t))
    };
    assert_eq!(zone([(-14_400, 1), (-18_000, 0)]), [-18_000, -18_000, -14_400, -14_400, -18_000]);
    assert_eq!(zone([(-18_000, 0), (-14_400, 1)]), [-18_000, -18_000, -18_000, -18_000, -14_400]);
    assert_eq!(zone([(-14_400, 1), (-10_800, 1)]), [-14_400, -14_400, -14_400, -14_400, -10_800]);
}

#[test]
fn the_systems_own_zone() {
    let z = TimeZone::local();
    assert!(z.offset_at(1_800_000_000).abs() <= 26 * 3600);
    assert_eq!(TimeZone::named("UTC").unwrap(), TimeZone::utc());
    for bad in ["", "/etc/passwd", "../../../etc/passwd", "Europe/../../x", "No/Such_Zone", "a\0b"] {
        assert!(TimeZone::named(bad).is_err(), "{bad:?}");
    }
    #[cfg(windows)]
    {
        let z = TimeZone::named("W. Europe Standard Time").unwrap();
        assert_eq!((z.offset_at(1_767_268_800), z.offset_at(1_782_907_200)), (3600, 7200));
        // 2006: the United States changed on other days than today's
        let ny = TimeZone::named("Eastern Standard Time").unwrap();
        assert_eq!((ny.offset_at(1_143_000_000), ny.offset_at(1_774_000_000)), (-18_000, -14_400));
    }
    #[cfg(unix)]
    if std::path::Path::new("/usr/share/zoneinfo/Europe/Paris").is_file() {
        let z = TimeZone::named("Europe/Paris").unwrap();
        assert_eq!((z.name(), z.offset_at(1_782_907_200)), ("Europe/Paris", 7200));
    }
}

/// The C library reads `TZ` and `/etc/localtime` as `local` does: `date` in a process with each `TZ`.
#[test]
#[cfg(unix)]
fn the_tz_variable_reads_as_date_reads_it() {
    if std::env::var_os("BK_TZ_CHILD").is_some() {
        println!("zone {}", TimeZone::local().offset_at(1_782_907_200));
        return;
    }
    let exe = std::env::current_exe().unwrap();
    for tz in [
        "Europe/Paris",
        ":America/New_York",
        "CET-1CEST,M3.5.0,M10.5.0/3",
        "",
        "UTC0",
        "/usr/share/zoneinfo/Asia/Kolkata",
    ] {
        let out = std::process::Command::new(&exe)
            .args(["--exact", "the_tz_variable_reads_as_date_reads_it", "--nocapture"])
            .envs([("BK_TZ_CHILD", "1"), ("TZ", tz)])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let ours: i32 = text.split("zone ").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap();
        let mut d = std::process::Command::new("date");
        d.env("TZ", tz);
        if cfg!(target_os = "macos") {
            d.args(["-r", "1782907200", "+%z"]);
        } else {
            d.args(["-d", "@1782907200", "+%z"]);
        }
        let Ok(o) = d.output() else { return };
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let n: i32 = s.parse().unwrap_or_else(|_| panic!("date gave {s:?}"));
        assert_eq!(ours, (n / 100) * 3600 + (n % 100) * 60, "TZ={tz}");
    }
}

#[test]
fn the_c_api() {
    let text = |f: &dyn Fn(*mut u8, usize, *mut usize) -> i32| {
        let mut n = 0;
        assert_eq!(f(std::ptr::null_mut(), 0, &mut n), BK_OK);
        let mut b = vec![0u8; n];
        assert_eq!(f(b.as_mut_ptr(), b.len(), &mut n), BK_OK);
        String::from_utf8(b).unwrap()
    };
    let before = bk_time_zone_live_handles();
    let mut z = std::ptr::null_mut();
    let b = file("Europe/Paris");
    unsafe {
        assert_eq!(bk_time_zone_from_tzif(c"Paris".as_ptr(), 5, b.as_ptr(), b.len(), &mut z), BK_OK);
        assert_eq!(text(&|p, n, l| bk_time_zone_name(z, p, n, l)), "Paris");
        assert_eq!(text(&|p, n, l| bk_time_zone_abbreviation(z, 1_782_907_200, p, n, l)), "CEST");
        let mut t = platform::LocalTime::default();
        assert_eq!(bk_time_zone_at(z, 1_782_907_200, &mut t), BK_OK);
        assert_eq!((t.year, t.month, t.day, t.hour, t.utc_offset, t.dst, t.weekday), (2026, 7, 1, 14, 7200, 1, 3));
        assert_eq!(bk_time_zone_at(z, 0, std::ptr::null_mut()), BK_ERR_NULL);
        assert_eq!(bk_time_zone_free(z), BK_OK);
        assert_eq!(bk_time_zone_free(z), BK_ERR_HANDLE);
        assert_eq!(bk_time_zone_at(z, 0, &mut t), BK_ERR_HANDLE);
        assert_eq!(bk_time_zone_from_tzif(std::ptr::null(), 0, b.as_ptr(), 50, &mut z), BK_ERR_DECODE);
        assert!(z.is_null());
        assert_eq!(bk_time_zone_from_posix(c"CET-1".as_ptr(), 5, &mut z), BK_OK);
        assert_eq!(bk_time_zone_free(z), BK_OK);
        assert_eq!(bk_time_zone_from_posix(std::ptr::null(), 0, &mut z), BK_ERR_DECODE);
        assert_eq!(bk_time_zone_fixed(100_000, &mut z), BK_ERR_INVALID);
        assert_eq!(bk_time_zone_named(c"No/Such".as_ptr(), 7, &mut z), BK_ERR_IO);
        assert_eq!(bk_time_zone_local(&mut z), BK_OK);
        assert_eq!(bk_time_zone_free(z), BK_OK);
        assert_eq!(bk_time_zone_local(std::ptr::null_mut()), BK_ERR_NULL);
        // a browser's date, in the system's zone
        let here = imaging::browse::format_time_in(std::time::UNIX_EPOCH, &platform::TimeZone::local());
        assert_eq!(text(&|p, n, l| bk_img_format_time(0, 0, BK_UTC_LOCAL, p, n, l)), here);
    }
    assert_eq!(bk_time_zone_live_handles(), before);
}
