//! NumPy's files: `.npy`, one array, and `.npz`, a zip archive of several.
//!
//! What is written here, NumPy reads, and the other way round, byte for byte for `.npy` (NumPy 2). All 13 types are read, in either order of
//! bytes and either order of axes. Files with other things in them (Python objects, text, dates, records, half
//! and extended precision) are an error of kind [`Unsupported`](ErrorKind::Unsupported). Nothing in a file is ever run, and memory
//! is asked for only once its bytes are there.
//!
//! ```
//! use brightkiln::num::{npy, Array};
//!
//! let a = Array::arange(0, 6, 1)?.reshape(&[2, 3])?;
//! let file = npy::write(&a)?;
//! assert_eq!(npy::read(&file)?.cast::<i32>()?, a);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```

use super::{AnyArray, DType, NumError};
use crate::compress::zip::{EntryOptions, ZipLimits, ZipReader, ZipWriter};
use crate::compress::CompressError;
use crate::ErrorKind;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

fn bad(message: impl Into<String>) -> NumError {
    NumError::new(ErrorKind::Decode, format!("not a good .npy file: {}", message.into()))
}

fn io(path: &Path, e: &std::io::Error) -> NumError {
    NumError::io(format!("{}: {e}", path.display()))
}

/// NumPy's short name for a type, with the order of its bytes.
fn descr(d: DType) -> &'static str {
    match d {
        DType::Bool => "|b1",
        DType::I8 => "|i1",
        DType::U8 => "|u1",
        DType::I16 => "<i2",
        DType::I32 => "<i4",
        DType::I64 => "<i8",
        DType::U16 => "<u2",
        DType::U32 => "<u4",
        DType::U64 => "<u8",
        DType::F32 => "<f4",
        DType::F64 => "<f8",
        DType::C64 => "<c8",
        DType::C128 => "<c16",
    }
}

/// The type that a short name stands for, and whether the highest byte comes first.
fn from_descr(s: &str) -> Result<(DType, bool), NumError> {
    let (order, name) = match s.as_bytes().first() {
        Some(b'<' | b'>' | b'=' | b'|') => s.split_at(1),
        _ => ("=", s),
    };
    let d = match name {
        "b1" | "?" => DType::Bool,
        "i1" => DType::I8,
        "i2" => DType::I16,
        "i4" => DType::I32,
        "i8" => DType::I64,
        "u1" => DType::U8,
        "u2" => DType::U16,
        "u4" => DType::U32,
        "u8" => DType::U64,
        "f4" => DType::F32,
        "f8" => DType::F64,
        "c8" => DType::C64,
        "c16" => DType::C128,
        _ => {
            let what = match name.as_bytes().first() {
                Some(b'O') => "Python objects, which only Python can read",
                Some(b'S' | b'U' | b'a' | b'T') => "text",
                Some(b'M' | b'm') => "dates or times",
                Some(b'V') => "records or raw bytes",
                Some(b'e'..=b'g') => "floating-point numbers of a size not read here",
                _ => "elements of an unknown type",
            };
            return Err(NumError::new(ErrorKind::Unsupported, format!("the .npy file holds {what} ({s:?})")));
        }
    };
    Ok((d, order == ">"))
}

/// The header's one value: a Python dictionary of three plain things.
struct Header<'a> {
    text: &'a str,
}

impl<'a> Header<'a> {
    fn eat(&mut self, c: char) -> bool {
        self.text = self.text.trim_start_matches([' ', '\t', '\n', '\r']);
        let rest = self.text.strip_prefix(c);
        self.text = rest.unwrap_or(self.text);
        rest.is_some()
    }

    fn need(&mut self, c: char) -> Result<(), NumError> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(bad(format!("there is no {c:?} where its header needs one")))
        }
    }

    fn string(&mut self) -> Result<&'a str, NumError> {
        let quote = if self.eat('\'') {
            '\''
        } else if self.eat('"') {
            '"'
        } else {
            '\0'
        };
        let end = self.text.find(quote).filter(|_| quote != '\0').ok_or_else(|| bad("its header needs a string"))?;
        let s = &self.text[..end];
        self.text = &self.text[end + 1..];
        if s.contains('\\') {
            return Err(bad("there is a backslash in its header"));
        }
        Ok(s)
    }

    /// A tuple of lengths; `None` for a number too large.
    fn shape(&mut self) -> Result<Vec<usize>, NumError> {
        self.need('(')?;
        let mut shape = Vec::new();
        while !self.eat(')') {
            let digits = self.text.bytes().take_while(u8::is_ascii_digit).count();
            let (n, rest) = self.text.split_at(digits);
            if digits == 0 {
                return Err(bad("its shape is not a tuple of whole numbers"));
            }
            shape.push(n.parse().map_err(|_| NumError::new(ErrorKind::Limit, format!("an axis {n} long")))?);
            // (Python 2 wrote long numbers with an L)
            self.text = rest.strip_prefix('L').unwrap_or(rest);
            if shape.len() > 64 {
                return Err(NumError::new(ErrorKind::Limit, "more than 64 dimensions"));
            }
            if !self.eat(',') {
                self.need(')')?;
                if shape.len() == 1 {
                    return Err(bad("its shape is a number, not a tuple"));
                }
                break;
            }
            self.eat(' ');
        }
        Ok(shape)
    }

    fn dictionary(mut self) -> Result<(&'a str, bool, Vec<usize>), NumError> {
        let (mut descr, mut fortran, mut shape) = (None, None, None);
        self.need('{')?;
        while !self.eat('}') {
            let key = self.string()?;
            self.need(':')?;
            self.eat(' ');
            match key {
                "descr" if descr.is_none() => {
                    if self.text.starts_with('[') {
                        return Err(NumError::new(ErrorKind::Unsupported, "the .npy file holds records"));
                    }
                    descr = Some(self.string()?);
                }
                "fortran_order" if fortran.is_none() => {
                    let (yes, no) = (self.text.strip_prefix("True"), self.text.strip_prefix("False"));
                    fortran = Some(yes.is_some());
                    self.text = yes.or(no).ok_or_else(|| bad("its fortran_order is not True or False"))?;
                }
                "shape" if shape.is_none() => shape = Some(self.shape()?),
                _ => return Err(bad(format!("its header has a {key:?} too many"))),
            }
            if !self.eat(',') {
                self.need('}')?;
                break;
            }
        }
        if !self.text.trim().is_empty() {
            return Err(bad("there is more after its header's value"));
        }
        match (descr, fortran, shape) {
            (Some(d), Some(f), Some(s)) => Ok((d, f, s)),
            _ => Err(bad("its header lacks descr, fortran_order or shape")),
        }
    }
}

/// What the header of an `.npy` file says: the type's short name, whether the first axis runs fastest, and the shape.
type Said<'a> = (&'a str, bool, Vec<usize>);

/// What the header of an `.npy` file says, and the bytes after it.
fn open(bytes: &[u8]) -> Result<(Said<'_>, &[u8]), NumError> {
    let rest = bytes.strip_prefix(b"\x93NUMPY").ok_or_else(|| bad("it does not start as one"))?;
    let (&[version, _], rest) = rest.split_first_chunk().ok_or_else(|| bad("it ends early"))?;
    let (len, rest) = match version {
        1 => rest.split_first_chunk().map(|(n, rest)| (usize::from(u16::from_le_bytes(*n)), rest)),
        2 | 3 => rest.split_first_chunk().map(|(n, rest)| (u32::from_le_bytes(*n) as usize, rest)),
        v => return Err(NumError::new(ErrorKind::Unsupported, format!("the .npy file is of version {v}, not 1 to 3"))),
    }
    .ok_or_else(|| bad("it ends early"))?;
    let (header, data) = rest.split_at_checked(len).ok_or_else(|| bad("it ends within its header"))?;
    let header = std::str::from_utf8(header).map_err(|_| bad("its header is not text"))?;
    Ok((Header { text: header }.dictionary()?, data))
}

/// Reads the bytes of an `.npy` file. Bytes after the array are left alone, as NumPy does.
pub fn read(bytes: &[u8]) -> Result<AnyArray, NumError> {
    let ((descr, fortran, mut shape), data) = open(bytes)?;
    let (dtype, swap) = from_descr(descr)?;
    if !fortran {
        return AnyArray::from_bytes(dtype, &shape, data, swap);
    }
    // the first axis runs fastest: as if the axes were the other way round
    shape.reverse();
    Ok(AnyArray::from_bytes(dtype, &shape, data, swap)?.transpose())
}

/// Reads an `.npy` file that holds one short word, such as the name of a layout in SciPy's files of sparse matrices.
fn read_word(bytes: &[u8]) -> Result<String, NumError> {
    let ((descr, _, shape), data) = open(bytes)?;
    // (characters of one byte, or of four in either order)
    let (wide, swap) = match descr.as_bytes() {
        [b'|' | b'<' | b'>' | b'=', b'S', ..] => (1, false),
        [b'<' | b'=', b'U', ..] => (4, false),
        [b'>', b'U', ..] => (4, true),
        _ => return Err(bad(format!("a word was expected, not {descr:?}"))),
    };
    let long = descr[2..].parse().ok().filter(|n| (1..=64).contains(n) && shape.is_empty());
    let text = long.and_then(|n: usize| data.get(..n * wide)).ok_or_else(|| bad("it does not hold one short word"))?;
    let of = |c: &[u8]| match *c {
        [a, b, c, d] if swap => u32::from_be_bytes([a, b, c, d]),
        [a, b, c, d] => u32::from_le_bytes([a, b, c, d]),
        _ => u32::from(c[0]),
    };
    // (filled up with zeros)
    let letters = text.chunks_exact(wide).map(of).take_while(|&c| c != 0);
    letters.map(|c| char::from_u32(c).ok_or_else(|| bad("a letter in it is none"))).collect()
}

/// The start of an `.npy` file, up to the numbers.
fn header(descr: &str, shape: &[usize]) -> Vec<u8> {
    let text = match shape {
        [n] => format!("({n},)"),
        s => format!("({})", s.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")),
    };
    let mut header = format!("{{'descr': '{descr}', 'fortran_order': False, 'shape': {text}, }}");
    // (NumPy leaves room for the first length to grow to 21 digits, and fills up to a multiple of 64 bytes)
    if let Some(n) = shape.first() {
        header.push_str(&" ".repeat(21 - n.to_string().len().min(21)));
    }
    let fill = 64 - (10 + header.len() + 1) % 64;
    header.push_str(&" ".repeat(fill));
    header.push('\n');
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    // (64 dimensions of 20 digits are far from the 65,535 bytes that this version has room for)
    out.extend_from_slice(&(header.len() as u16).to_le_bytes());
    out.extend_from_slice(header.as_bytes());
    out
}

/// The bytes of an `.npy` file with this array.
pub fn write(array: impl Into<AnyArray>) -> Result<Vec<u8>, NumError> {
    let array = array.into();
    let mut out = header(descr(array.dtype()), array.shape());
    array.put_bytes(&mut out)?;
    Ok(out)
}

/// The bytes of an `.npy` file with one word of plain letters.
pub(super) fn write_word(word: &str) -> Vec<u8> {
    let mut out = header(&format!("|S{}", word.len()), &[]);
    out.extend_from_slice(word.as_bytes());
    out
}

/// Reads an `.npy` file.
pub fn load(path: impl AsRef<Path>) -> Result<AnyArray, NumError> {
    let path = path.as_ref();
    read(&std::fs::read(path).map_err(|e| io(path, &e))?)
}

/// Writes an `.npy` file, over any that is there.
pub fn save(path: impl AsRef<Path>, array: impl Into<AnyArray>) -> Result<(), NumError> {
    let path = path.as_ref();
    std::fs::write(path, write(array)?).map_err(|e| io(path, &e))
}

fn zip(e: CompressError) -> NumError {
    use crate::compress::ErrorKind as Zip;
    let kind = match e.kind {
        Zip::Limit => ErrorKind::Limit,
        Zip::Invalid => ErrorKind::Invalid,
        Zip::Io => ErrorKind::Io,
        Zip::Unsupported => ErrorKind::Unsupported,
        _ => ErrorKind::Decode,
    };
    NumError::new(kind, e.to_string())
}

/// The source of an [`Npz`].
trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

/// An `.npz` file open for reading. Each array is read when it is asked for.
///
/// ```
/// use brightkiln::compress::zip::ZipLimits;
/// use brightkiln::num::{npy, AnyArray, Array};
///
/// let a = AnyArray::from(Array::from(vec![1.5, 2.5]));
/// let b = AnyArray::from(Array::scalar(true));
/// let file = npy::write_npz(&[("a", &a), ("b", &b)], true)?;
/// let mut npz = npy::Npz::from_bytes(file, &ZipLimits::default())?;
/// assert_eq!(npz.names(), ["a", "b"]);
/// assert_eq!(npz.read("a")?, a);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub struct Npz {
    zip: ZipReader<Box<dyn Source>>,
    names: Vec<String>,
}

impl std::fmt::Debug for Npz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Npz").field("names", &self.names).finish()
    }
}

impl Npz {
    fn new(source: Box<dyn Source>, limits: &ZipLimits) -> Result<Npz, NumError> {
        let zip = ZipReader::new(source, limits).map_err(zip)?;
        // (of two entries with one name the last counts, as in Python)
        let names = zip.entries().iter().enumerate().filter(|(i, e)| zip.index_of(&e.name) == Some(*i));
        let names = names.filter_map(|(_, e)| e.name.strip_suffix(".npy")).map(str::to_string).collect();
        Ok(Npz { zip, names })
    }

    /// Opens the file at `path`. An array is an error if it is larger than the limits have it (1 GiB each, 4 GiB together, by default): a small
    /// archive can hold a very large one.
    pub fn open(path: impl AsRef<Path>, limits: &ZipLimits) -> Result<Npz, NumError> {
        let path = path.as_ref();
        let file = std::fs::File::open(path).map_err(|e| io(path, &e))?;
        Npz::new(Box::new(std::io::BufReader::new(file)), limits)
    }

    /// Opens a file's bytes.
    pub fn from_bytes(bytes: Vec<u8>, limits: &ZipLimits) -> Result<Npz, NumError> {
        Npz::new(Box::new(Cursor::new(bytes)), limits)
    }

    /// The names of the arrays, in the file's order, without `.npy`. What else is in the archive is left out.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Reads an array.
    pub fn read(&mut self, name: &str) -> Result<AnyArray, NumError> {
        read(&self.bytes(name)?)
    }

    /// Reads an array that holds one word.
    pub(super) fn read_word(&mut self, name: &str) -> Result<String, NumError> {
        read_word(&self.bytes(name)?)
    }

    fn bytes(&mut self, name: &str) -> Result<Vec<u8>, NumError> {
        if !self.names.iter().any(|n| n == name) {
            return Err(NumError::invalid(format!("there is no array {name:?} in the .npz file")));
        }
        self.zip.read_name(&format!("{name}.npy")).map_err(zip)
    }
}

/// The bytes of an `.npz` file with these arrays under their names, compressed or not.
pub fn write_npz(arrays: &[(&str, &AnyArray)], compressed: bool) -> Result<Vec<u8>, NumError> {
    for (i, (name, _)) in arrays.iter().enumerate() {
        if name.is_empty() || arrays[..i].iter().any(|(n, _)| n == name) {
            return Err(NumError::invalid(format!("the name {name:?} is empty or there twice")));
        }
    }
    archive(arrays.iter().map(|(name, array)| (*name, write(*array))), compressed)
}

/// An `.npz` file of `.npy` files, each made when its turn comes.
pub(super) fn archive<'a>(
    files: impl Iterator<Item = (&'a str, Result<Vec<u8>, NumError>)>,
    compressed: bool,
) -> Result<Vec<u8>, NumError> {
    let options = if compressed { EntryOptions::default() } else { EntryOptions::stored() };
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, file) in files {
        out.add(&format!("{name}.npy"), &file?, &options).map_err(zip)?;
    }
    Ok(out.finish().map_err(zip)?.into_inner())
}

/// Writes an `.npz` file, over any that is there.
pub fn save_npz(path: impl AsRef<Path>, arrays: &[(&str, &AnyArray)], compressed: bool) -> Result<(), NumError> {
    let path = path.as_ref();
    std::fs::write(path, write_npz(arrays, compressed)?).map_err(|e| io(path, &e))
}
