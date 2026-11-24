//! The TIFF container: the header, image file directories (IFDs) and their entries, with every offset and count
//! checked against the file.

use super::super::ImagingError;

/// The file's byte order and offset size, with checked reads.
#[derive(Clone, Copy)]
pub(crate) struct Bytes<'a> {
    pub(crate) b: &'a [u8],
    pub(crate) big_endian: bool,
    pub(crate) big_tiff: bool,
}

fn past_end(what: &str, at: u64) -> ImagingError {
    ImagingError::format(format!("TIFF {what} runs past the end of the file")).at(at)
}

impl<'a> Bytes<'a> {
    pub(crate) fn len(&self) -> u64 {
        self.b.len() as u64
    }

    /// `n` bytes at `at`, or an error naming `what`.
    pub(crate) fn slice(&self, at: u64, n: u64, what: &str) -> Result<&'a [u8], ImagingError> {
        match at.checked_add(n) {
            Some(end) if end <= self.len() => Ok(&self.b[at as usize..end as usize]),
            _ => Err(past_end(what, at)),
        }
    }

    pub(crate) fn u16_of(&self, s: &[u8]) -> u16 {
        let a = [s[0], s[1]];
        if self.big_endian {
            u16::from_be_bytes(a)
        } else {
            u16::from_le_bytes(a)
        }
    }

    pub(crate) fn u32_of(&self, s: &[u8]) -> u32 {
        let a = [s[0], s[1], s[2], s[3]];
        if self.big_endian {
            u32::from_be_bytes(a)
        } else {
            u32::from_le_bytes(a)
        }
    }

    pub(crate) fn u64_of(&self, s: &[u8]) -> u64 {
        let a = [s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]];
        if self.big_endian {
            u64::from_be_bytes(a)
        } else {
            u64::from_le_bytes(a)
        }
    }

    /// An offset (4 bytes, or 8 in BigTIFF) from the start of `s`.
    fn offset_of(&self, s: &[u8]) -> u64 {
        if self.big_tiff {
            self.u64_of(s)
        } else {
            self.u32_of(s) as u64
        }
    }
}

/// Reads the header: the byte order, BigTIFF or not, and the first IFD's offset.
pub(crate) fn header(b: &[u8]) -> Result<(Bytes<'_>, u64), ImagingError> {
    if b.len() < 8 {
        return Err(ImagingError::format("TIFF header is cut short").at(0));
    }
    let big_endian = match &b[0..2] {
        b"II" => false,
        b"MM" => true,
        _ => return Err(ImagingError::format("not a TIFF file").at(0)),
    };
    let mut r = Bytes { b, big_endian, big_tiff: false };
    match r.u16_of(&b[2..4]) {
        42 => Ok((r, r.u32_of(&b[4..8]) as u64)),
        43 => {
            if b.len() < 16 {
                return Err(ImagingError::format("BigTIFF header is cut short").at(0));
            }
            if r.u16_of(&b[4..6]) != 8 || r.u16_of(&b[6..8]) != 0 {
                return Err(ImagingError::format("BigTIFF header has an offset size other than 8").at(4));
            }
            r.big_tiff = true;
            Ok((r, r.u64_of(&b[8..16])))
        }
        _ => Err(ImagingError::format("not a TIFF file").at(2)),
    }
}

/// The size of one value of a field type, or `None` for unknown types.
pub(crate) fn type_size(t: u16) -> Option<u64> {
    Some(match t {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 | 16 | 17 | 18 => 8,
        _ => return None,
    })
}

/// One directory entry.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub(crate) tag: u16,
    pub(crate) typ: u16,
    pub(crate) count: u64,
    /// Where the entry is in the file.
    pub(crate) at: u64,
    /// Where its value is (inside the entry when it fits), and its size in bytes; `None` for unknown types or
    /// sizes that overflow.
    pub(crate) value: Option<(u64, u64)>,
}

/// One image file directory.
#[derive(Clone, Debug)]
pub(crate) struct Ifd {
    /// Where it starts.
    pub(crate) offset: u64,
    pub(crate) entries: Vec<Entry>,
    /// The next IFD's offset (0 for none).
    pub(crate) next: u64,
    /// Where the directory itself ends (after the next-IFD offset).
    pub(crate) end: u64,
}

/// Reads the IFD at `offset`. `budget` counts entries still allowed across the file (against IFDs that overlap
/// each other to multiply the work).
pub(crate) fn read_ifd(r: &Bytes, offset: u64, budget: &mut u64) -> Result<Ifd, ImagingError> {
    let (count_size, entry_size, off_size) = if r.big_tiff { (8u64, 20u64, 8u64) } else { (2, 12, 4) };
    let head = r.slice(offset, count_size, "directory")?;
    let n = if r.big_tiff { r.u64_of(head) } else { r.u16_of(head) as u64 };
    let body =
        n.checked_mul(entry_size).and_then(|s| s.checked_add(off_size)).ok_or_else(|| past_end("directory", offset))?;
    let all = r.slice(offset + count_size, body, "directory")?;
    if n > *budget {
        return Err(ImagingError::format("TIFF directories hold more entries than the file has room for").at(offset));
    }
    *budget -= n;
    let mut entries = Vec::with_capacity(n as usize);
    let inline = if r.big_tiff { 8 } else { 4 };
    for i in 0..n {
        let e = &all[(i * entry_size) as usize..((i + 1) * entry_size) as usize];
        let at = offset + count_size + i * entry_size;
        let tag = r.u16_of(&e[0..2]);
        let typ = r.u16_of(&e[2..4]);
        let (count, vpos) = if r.big_tiff { (r.u64_of(&e[4..12]), 12) } else { (r.u32_of(&e[4..8]) as u64, 8) };
        let value = type_size(typ).and_then(|s| s.checked_mul(count)).map(|size| {
            if size <= inline {
                (at + vpos, size)
            } else {
                (r.offset_of(&e[vpos as usize..]), size)
            }
        });
        entries.push(Entry { tag, typ, count, at, value });
    }
    let next = r.offset_of(&all[(n * entry_size) as usize..]);
    Ok(Ifd { offset, entries, next, end: offset + count_size + body })
}

/// Tags.
pub(crate) mod tag {
    pub(crate) const NEW_SUBFILE_TYPE: u16 = 254;
    pub(crate) const WIDTH: u16 = 256;
    pub(crate) const HEIGHT: u16 = 257;
    pub(crate) const BITS: u16 = 258;
    pub(crate) const COMPRESSION: u16 = 259;
    pub(crate) const PHOTOMETRIC: u16 = 262;
    pub(crate) const FILL_ORDER: u16 = 266;
    pub(crate) const DESCRIPTION: u16 = 270;
    pub(crate) const MAKE: u16 = 271;
    pub(crate) const MODEL: u16 = 272;
    pub(crate) const STRIP_OFFSETS: u16 = 273;
    pub(crate) const ORIENTATION: u16 = 274;
    pub(crate) const SAMPLES: u16 = 277;
    pub(crate) const ROWS_PER_STRIP: u16 = 278;
    pub(crate) const STRIP_COUNTS: u16 = 279;
    pub(crate) const X_RES: u16 = 282;
    pub(crate) const Y_RES: u16 = 283;
    pub(crate) const PLANAR: u16 = 284;
    pub(crate) const T4_OPTIONS: u16 = 292;
    pub(crate) const T6_OPTIONS: u16 = 293;
    pub(crate) const RES_UNIT: u16 = 296;
    pub(crate) const PAGE_NUMBER: u16 = 297;
    pub(crate) const SOFTWARE: u16 = 305;
    pub(crate) const DATE_TIME: u16 = 306;
    pub(crate) const ARTIST: u16 = 315;
    pub(crate) const PREDICTOR: u16 = 317;
    pub(crate) const COLOR_MAP: u16 = 320;
    pub(crate) const TILE_WIDTH: u16 = 322;
    pub(crate) const TILE_HEIGHT: u16 = 323;
    pub(crate) const TILE_OFFSETS: u16 = 324;
    pub(crate) const TILE_COUNTS: u16 = 325;
    pub(crate) const INK_SET: u16 = 332;
    pub(crate) const NUMBER_OF_INKS: u16 = 334;
    pub(crate) const EXTRA_SAMPLES: u16 = 338;
    pub(crate) const SAMPLE_FORMAT: u16 = 339;
    pub(crate) const JPEG_TABLES: u16 = 347;
    pub(crate) const YCBCR_SUBSAMPLING: u16 = 530;
    pub(crate) const YCBCR_POSITIONING: u16 = 531;
    pub(crate) const REFERENCE_BLACK_WHITE: u16 = 532;
    pub(crate) const XMP: u16 = 700;
    pub(crate) const COPYRIGHT: u16 = 33432;
    pub(crate) const EXIF_IFD: u16 = 34665;
    pub(crate) const ICC: u16 = 34675;
    pub(crate) const GPS_IFD: u16 = 34853;
    pub(crate) const INTEROP_IFD: u16 = 40965;
}

impl Ifd {
    pub(crate) fn get(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }
}

/// Typed reads of entry values.
impl<'a> Bytes<'a> {
    /// The entry's value bytes.
    pub(crate) fn value(&self, e: &Entry) -> Result<&'a [u8], ImagingError> {
        match e.value {
            Some((at, size)) => self.slice(at, size, "field value").map_err(|_| {
                ImagingError::format(format!("TIFF tag {} value runs past the end of the file", e.tag)).at(e.at)
            }),
            None => {
                Err(ImagingError::format(format!("TIFF tag {} has an unknown field type {}", e.tag, e.typ)).at(e.at))
            }
        }
    }

    /// The entry's values as unsigned integers (BYTE, SHORT, LONG, LONG8 and the IFD types).
    pub(crate) fn uints(&self, e: &Entry) -> Result<Vec<u64>, ImagingError> {
        let v = self.value(e)?;
        let n = e.count as usize;
        let mut out = Vec::with_capacity(n);
        match e.typ {
            1 | 7 => out.extend(v.iter().map(|&b| b as u64)),
            3 => out.extend(v.as_chunks::<2>().0.iter().map(|c| self.u16_of(c) as u64)),
            4 | 13 => out.extend(v.as_chunks::<4>().0.iter().map(|c| self.u32_of(c) as u64)),
            16 | 18 => out.extend(v.as_chunks::<8>().0.iter().map(|c| self.u64_of(c))),
            t => {
                return Err(ImagingError::format(format!(
                    "TIFF tag {} has field type {t}, not an unsigned integer",
                    e.tag
                ))
                .at(e.at))
            }
        }
        Ok(out)
    }

    /// The entry's first value as an unsigned integer.
    pub(crate) fn uint(&self, e: &Entry) -> Result<u64, ImagingError> {
        if e.count == 0 {
            return Err(ImagingError::format(format!("TIFF tag {} has no value", e.tag)).at(e.at));
        }
        let one = Entry { count: 1, value: e.value.map(|(at, _)| (at, type_size(e.typ).unwrap_or(0))), ..*e };
        Ok(self.uints(&one)?[0])
    }

    /// The entry's first value as a rational (numerator, denominator).
    pub(crate) fn rational(&self, e: &Entry) -> Result<(u32, u32), ImagingError> {
        if e.typ != 5 || e.count == 0 {
            return Err(ImagingError::format(format!("TIFF tag {} is not a rational", e.tag)).at(e.at));
        }
        let v = self.value(e)?;
        Ok((self.u32_of(&v[0..4]), self.u32_of(&v[4..8])))
    }
}
