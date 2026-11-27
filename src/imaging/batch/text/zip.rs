//! The option sets of [`compress::zip`](crate::compress::zip) in JSON, for the C and Python APIs.

use super::doc::{read_obj, write_obj};
use super::io::{text_names, Ctx, Obj, Text};
use crate::compress::zip::{DosTime, EntryOptions, Method, Zip64, ZipLimits};
use crate::data::{DataError, Kind, Node, Value};

impl Text for Method {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Method> {
        match n.as_str() {
            Some("stored") => Some(Method::Stored),
            Some("deflated") => Some(Method::Deflated),
            _ => {
                c.expected(n, "a method name (\"stored\" or \"deflated\")");
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            Method::Stored => Some(Value::String("stored".into())),
            Method::Deflated => Some(Value::String("deflated".into())),
            Method::Other(n) => {
                c.fail_plain(format!("method {n} cannot be written"));
                None
            }
        }
    }
    fn same(&self, o: &Method) -> bool {
        self == o
    }
}

text_names!(Zip64, "ZIP64 choice", { Zip64::Auto => "auto", Zip64::Always => "always" });

impl Text for DosTime {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<DosTime> {
        if n.kind() != Kind::Array {
            c.expected(n, "a time [year, month, day, hour, minute, second]");
            return None;
        }
        let [y, mo, d, h, mi, s] = <[u16; 6]>::get(c, n)?;
        let small = |v: u16| u8::try_from(v).unwrap_or(u8::MAX);
        match DosTime::new(y, small(mo), small(d), small(h), small(mi), small(s)) {
            Some(t) => Some(t),
            None => {
                c.fail(n, "a zip time is from 1980 to 2107, with month, day, hour, minute and second in range");
                None
            }
        }
    }
    fn put(&self, _c: &mut Ctx<'_>) -> Option<Value> {
        let (y, mo, d, h, mi, s) = self.parts();
        Some(Value::Array([y as i64, mo as i64, d as i64, h as i64, mi as i64, s as i64].map(Value::Int).to_vec()))
    }
    fn same(&self, o: &DosTime) -> bool {
        self == o
    }
}

fn entry_fields(o: &mut Obj<'_, '_, '_>, v: &mut EntryOptions) {
    let d = EntryOptions::default();
    o.opt("method", &mut v.method, &d.method);
    o.opt("level", &mut v.level, &d.level);
    o.check("level", v.level <= 9, "the DEFLATE level is 0 to 9");
    o.opt("zip64", &mut v.zip64, &d.zip64);
    o.opt("time", &mut v.time, &d.time);
    o.some("modified", &mut v.modified);
    o.some("attributes", &mut v.external_attributes);
    o.opt("comment", &mut v.comment, &d.comment);
}

super::io::text_struct!(ZipLimits, limit_fields);

fn limit_fields(o: &mut Obj<'_, '_, '_>, v: &mut ZipLimits) {
    let d = ZipLimits::default();
    o.opt("max_entries", &mut v.max_entries, &d.max_entries);
    o.opt("max_entry_size", &mut v.max_entry_size, &d.max_entry_size);
    o.opt("max_total", &mut v.max_total, &d.max_total);
}

impl EntryOptions {
    /// Reads entry options from JSON text: `method` (`"stored"` or `"deflated"`), `level` (0 to 9), `zip64`
    /// (`"auto"` or `"always"`), `time` (`[year, month, day, hour, minute, second]`), `modified` (seconds since
    /// 1970), `attributes` (the external attributes) and `comment`. The raw extra fields are not part of the
    /// text.
    ///
    /// ```
    /// use brightkiln::compress::zip::{DosTime, EntryOptions, Method};
    /// let o = EntryOptions::from_text(r#"{"method": "stored", "time": [2026, 11, 26, 9, 30, 0]}"#).unwrap();
    /// assert_eq!((o.method, o.time), (Method::Stored, DosTime::new(2026, 11, 26, 9, 30, 0).unwrap()));
    /// assert_eq!(o.to_text().unwrap(), r#"{"method": "stored", "time": [2026, 11, 26, 9, 30, 0]}"#);
    /// assert!(EntryOptions::from_text(r#"{"level": 12}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<EntryOptions, DataError> {
        read_obj(text, EntryOptions::default(), entry_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out (the raw extra fields are not
    /// written).
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, entry_fields)
    }
}

impl ZipLimits {
    /// Reads limits from JSON text: `max_entries`, `max_entry_size` and `max_total`.
    ///
    /// ```
    /// use brightkiln::compress::zip::ZipLimits;
    /// let l = ZipLimits::from_text(r#"{"max_entries": 10}"#).unwrap();
    /// assert_eq!((l.max_entries, l.max_total), (10, ZipLimits::default().max_total));
    /// assert_eq!(l.to_text().unwrap(), r#"{"max_entries": 10}"#);
    /// ```
    pub fn from_text(text: &str) -> Result<ZipLimits, DataError> {
        read_obj(text, ZipLimits::default(), limit_fields)
    }

    /// The limits as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, limit_fields)
    }
}
