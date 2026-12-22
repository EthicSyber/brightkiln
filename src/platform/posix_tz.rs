//! The POSIX `TZ` text (`CET-1CEST,M3.5.0,M10.5.0/3`): a zone's offsets and, with daylight saving time, the two
//! changes of every year. It is the footer of a TZif file (the rule for times after its table), what the `TZ`
//! variable may hold, and the form Windows' rules are turned into. Read with the TZif footer's extensions
//! (RFC 9636: a change's time may be from -167 to 167 hours).

use super::{civil, days, is_leap, PlatformError};

/// No offset is further than this from UTC (POSIX hours go up to 24:59:59).
pub(super) const MAX_OFFSET: i32 = 26 * 3600;

/// The offset in force at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Offset {
    pub seconds: i32,
    pub dst: bool,
    pub name: String,
}

/// The day of a year a change falls on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Day {
    /// `Jn`: 1 to 365, 29 February never counted.
    Julian(u32),
    /// `n`: 0 to 365, 29 February counted.
    Zero(u32),
    /// `Mm.w.d`: weekday `d` (0 Sunday) of week `w` (5: the last) of month `m`.
    Month(u32, u32, u32),
}

impl Day {
    /// Days from 1970-01-01, in year `y`.
    fn in_year(self, y: i64) -> i64 {
        let jan1 = days(y, 1, 1);
        match self {
            Day::Julian(n) => jan1 + i64::from(n) - 1 + i64::from(n >= 60 && is_leap(y)),
            Day::Zero(n) => jan1 + i64::from(n),
            Day::Month(m, w, d) => {
                let first = days(y, m, 1);
                // 1970-01-01 was a Thursday (4)
                let wd = (first + 4).rem_euclid(7);
                let mut day = first + (i64::from(d) - wd).rem_euclid(7) + 7 * (i64::from(w) - 1);
                let next = if m == 12 { days(y + 1, 1, 1) } else { days(y, m + 1, 1) };
                while day >= next {
                    day -= 7;
                }
                day
            }
        }
    }
}

/// Daylight saving time: its offset and when it starts and ends (each day's time in the offset in force before it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Dst {
    pub offset: Offset,
    pub start: (Day, i32),
    pub end: (Day, i32),
}

/// A zone's rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Rule {
    pub std: Offset,
    pub dst: Option<Dst>,
}

impl Rule {
    /// The offset in force at `t` (seconds from 1970, UTC).
    pub fn at(&self, t: i64) -> &Offset {
        let Some(d) = &self.dst else { return &self.std };
        // dates and weekdays repeat every 400 years, so no time is too far off to work out
        let t = t.rem_euclid(146_097 * 86_400);
        let (y, _, _) = civil((t + i64::from(self.std.seconds)).div_euclid(86_400));
        // the last change at or before `t`, among the years around it (a change's time may reach over New Year); at
        // the same instant a start wins, as when one year's end meets the next one's start (summer time all year)
        let mut last: Option<(i64, bool)> = None;
        for y in y - 1..=y + 1 {
            let start = d.start.0.in_year(y) * 86_400 + i64::from(d.start.1) - i64::from(self.std.seconds);
            let end = d.end.0.in_year(y) * 86_400 + i64::from(d.end.1) - i64::from(d.offset.seconds);
            for c in [(start, true), (end, false)] {
                if c.0 <= t && last.is_none_or(|l| c > l) {
                    last = Some(c);
                }
            }
        }
        if last.is_some_and(|l| l.1) {
            &d.offset
        } else {
            &self.std
        }
    }

    /// Reads the text.
    pub fn parse(text: &str) -> Result<Rule, PlatformError> {
        let bad = |what: &str| {
            let shown: String = text.chars().take(60).collect();
            PlatformError::new(crate::ErrorKind::Decode, format!("not a POSIX time zone ({what}): {shown:?}"))
        };
        let mut r = Reader { b: text.as_bytes(), i: 0 };
        let name = r.name().ok_or_else(|| bad("its name"))?;
        let west = r.time(24).ok_or_else(|| bad("its offset"))?;
        let std = Offset { seconds: -west, dst: false, name };
        if r.done() {
            return Ok(Rule { std, dst: None });
        }
        let name = r.name().ok_or_else(|| bad("the summer time's name"))?;
        let seconds = match r.peek() {
            None | Some(b',') => std.seconds + 3600,
            _ => -r.time(24).ok_or_else(|| bad("the summer time's offset"))?,
        };
        let offset = Offset { seconds, dst: true, name };
        // no rule given: the United States' of today, as other readers take it
        let (mut start, mut end) = ((Day::Month(3, 2, 0), 7200), (Day::Month(11, 1, 0), 7200));
        if !r.done() {
            start = r.change().ok_or_else(|| bad("when summer time starts"))?;
            end = r.change().ok_or_else(|| bad("when summer time ends"))?;
            if !r.done() {
                return Err(bad("text after it"));
            }
        }
        Ok(Rule { std, dst: Some(Dst { offset, start, end }) })
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn done(&self) -> bool {
        self.i >= self.b.len()
    }

    fn eat(&mut self, c: u8) -> bool {
        let hit = self.peek() == Some(c);
        self.i += usize::from(hit);
        hit
    }

    /// Three letters or more, or `<...>` with digits and signs too.
    fn name(&mut self) -> Option<String> {
        let quoted = self.eat(b'<');
        let from = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic() || quoted && matches!(c, b'0'..=b'9' | b'+' | b'-')) {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[from..self.i]).ok()?.to_string();
        ((3..=32).contains(&s.len()) && (!quoted || self.eat(b'>'))).then_some(s)
    }

    fn number(&mut self, most: u32) -> Option<u32> {
        let from = self.i;
        let mut n = 0u32;
        while let Some(c @ b'0'..=b'9') = self.peek() {
            if self.i - from >= 3 {
                return None;
            }
            n = n * 10 + u32::from(c - b'0');
            self.i += 1;
        }
        (self.i > from && n <= most).then_some(n)
    }

    /// `[+-]hh[:mm[:ss]]` in seconds.
    fn time(&mut self, hours: u32) -> Option<i32> {
        let minus = self.eat(b'-');
        if !minus {
            self.eat(b'+');
        }
        let mut s = self.number(hours)? * 3600;
        if self.eat(b':') {
            s += self.number(59)? * 60;
            if self.eat(b':') {
                s += self.number(59)?;
            }
        }
        Some(if minus { -(s as i32) } else { s as i32 })
    }

    /// `,day[/time]`.
    fn change(&mut self) -> Option<(Day, i32)> {
        if !self.eat(b',') {
            return None;
        }
        let day = if self.eat(b'M') {
            let m = self.number(12).filter(|&m| m > 0)?;
            let w = self.eat(b'.').then(|| self.number(5)).flatten().filter(|&w| w > 0)?;
            let d = self.eat(b'.').then(|| self.number(6)).flatten()?;
            Day::Month(m, w, d)
        } else if self.eat(b'J') {
            Day::Julian(self.number(365).filter(|&n| n > 0)?)
        } else {
            Day::Zero(self.number(365)?)
        };
        let time = if self.eat(b'/') { self.time(167)? } else { 7200 };
        Some((day, time))
    }
}
