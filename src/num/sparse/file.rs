//! SciPy's files of sparse matrices: `.npz` archives with the parts of a matrix and the name of its layout.

use super::super::npy::{self, Npz};
use super::super::{AnyArray, Array, NumError, Number};
use super::{filled, push, sized, Sparse};
use crate::compress::zip::ZipLimits;
use crate::ErrorKind;
use std::path::Path;

fn bad(message: impl Into<String>) -> NumError {
    NumError::new(ErrorKind::Decode, format!("not a good file of a sparse matrix: {}", message.into()))
}

/// What is wrong with a matrix made from a file is wrong with the file.
fn of_file(e: NumError) -> NumError {
    if e.kind == ErrorKind::Invalid {
        bad(e.message)
    } else {
        e
    }
}

/// Reads the bytes of an `.npz` file that SciPy's `save_npz` or [`write()`] made, in any of the layouts that SciPy saves: by rows, by columns, as triplets, as diagonals
/// and as blocks. Numbers of another type are cast to `T`, by the rules of [`Array::cast`].
///
/// A file that asks for more memory than `limits` allow for one array is an error, and nothing in a file is ever run.
///
/// ```
/// use brightkiln::num::sparse::{self, Sparse};
/// let a = Sparse::from_triplets([1000, 1000], [(3, 999, 1.5)])?;
/// let file = sparse::write(&a, true)?;
/// assert_eq!(sparse::read::<f64>(file, &Default::default())?, a);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn read<T: Number>(bytes: Vec<u8>, limits: &ZipLimits) -> Result<Sparse<T>, NumError> {
    from_npz(Npz::from_bytes(bytes, limits)?, limits)
}

/// Reads a file that SciPy's `save_npz` or [`save`] made, as [`read()`] does.
pub fn load<T: Number>(path: impl AsRef<Path>, limits: &ZipLimits) -> Result<Sparse<T>, NumError> {
    from_npz(Npz::open(path, limits)?, limits)
}

/// The bytes of an `.npz` file that SciPy's `load_npz` reads (a `csr_array`), compressed or not.
pub fn write<T: Number>(a: &Sparse<T>, compressed: bool) -> Result<Vec<u8>, NumError>
where
    AnyArray: From<Array<T>>,
{
    // (SciPy uses the small type where it is enough)
    let small = a.stored().max(a.shape[1]) <= i32::MAX as usize;
    let places = |v: &mut dyn ExactSizeIterator<Item = i64>| -> Result<Vec<u8>, NumError> {
        let mut out = super::room(v.len())?;
        out.extend(v);
        let all = Array::from(out);
        if small {
            npy::write(all.cast::<i32>()?)
        } else {
            npy::write(all)
        }
    };
    let names = ["indices", "indptr", "format", "shape", "data", "_is_array"];
    let files = names.iter().map(|&name| {
        let file = match name {
            "indices" => places(&mut a.columns.iter().map(|&j| i64::from(j))),
            "indptr" => places(&mut a.starts.iter().map(|&s| s as i64)),
            "format" => Ok(npy::write_word("csr")),
            "shape" => npy::write(Array::from(a.shape.map(|d| d as i64).to_vec())),
            "data" => npy::write(Array::from(&a.values[..])),
            _ => npy::write(Array::scalar(true)),
        };
        (name, file)
    });
    npy::archive(files, compressed)
}

/// Writes an `.npz` file that SciPy's `load_npz` reads, over any that is there.
pub fn save<T: Number>(path: impl AsRef<Path>, a: &Sparse<T>, compressed: bool) -> Result<(), NumError>
where
    AnyArray: From<Array<T>>,
{
    let path = path.as_ref();
    std::fs::write(path, write(a, compressed)?).map_err(|e| NumError::io(format!("{}: {e}", path.display())))
}

/// Whole numbers that are not below 0.
fn places(file: &mut Npz, name: &str) -> Result<Vec<usize>, NumError> {
    let a = file.read(name)?;
    if a.ndim() != 1 || !a.dtype().is_integer() {
        return Err(bad(format!("{name} is not a list of whole numbers")));
    }
    let a = a.cast::<i64>()?;
    let mut out = super::room(a.len())?;
    for k in a.iter() {
        out.push(usize::try_from(k).map_err(|_| bad(format!("there is {k} in {name}")))?);
    }
    Ok(out)
}

fn from_npz<T: Number>(mut file: Npz, limits: &ZipLimits) -> Result<Sparse<T>, NumError> {
    if !file.names().iter().any(|n| n == "format") {
        return Err(bad("it has no entry \"format\""));
    }
    let layout = file.read_word("format")?;
    let shape: [usize; 2] = places(&mut file, "shape")?
        .try_into()
        .map_err(|s: Vec<usize>| NumError::new(ErrorKind::Unsupported, format!("a sparse array of shape {s:?}")))?;
    let [m, n] = sized(shape)?;
    // (the rows and columns are a number in the file, and cost memory)
    let fits = |d: usize| {
        if (d as u64 + 1).saturating_mul(8) > limits.max_entry_size {
            return Err(NumError::new(ErrorKind::Limit, format!("a sparse matrix of {m} x {n} is over the limit")));
        }
        Ok(())
    };
    let data = file.read("data")?.cast::<T>()?;
    let flat = |a: Array<T>| -> Result<Vec<T>, NumError> {
        if a.ndim() != 1 {
            return Err(bad(format!("its data has the shape {:?}", a.shape())));
        }
        Ok(a.compact()?.to_vec())
    };
    let narrow = |v: Vec<usize>, n: usize| -> Result<Vec<u32>, NumError> {
        let mut out = super::room(v.len())?;
        for j in v {
            if j >= n {
                return Err(bad(format!("there is a place {j} on an axis of {n}")));
            }
            out.push(j as u32);
        }
        Ok(out)
    };
    match layout.as_str() {
        "csr" | "csc" => {
            let down = layout == "csc";
            let (m, n) = if down { (n, m) } else { (m, n) };
            let (starts, columns) = (places(&mut file, "indptr")?, narrow(places(&mut file, "indices")?, n)?);
            let a = Sparse::from_parts([m, n], starts, columns, flat(data)?).map_err(of_file)?;
            if down {
                fits(n)?;
                return a.transpose();
            }
            Ok(a)
        }
        "coo" => {
            fits(m)?;
            let (rows, columns) = if file.names().iter().any(|n| n == "coords") {
                let all = file.read("coords")?;
                if all.ndim() != 2 || all.shape()[0] != 2 || !all.dtype().is_integer() {
                    return Err(bad("its coords are not two lists of whole numbers"));
                }
                let all = all.cast::<u64>().map_err(|_| bad("there is a place below 0"))?.to_vec();
                let all: Vec<usize> = all.into_iter().map(|k| usize::try_from(k).unwrap_or(usize::MAX)).collect();
                let (r, c) = all.split_at(all.len() / 2);
                (r.to_vec(), c.to_vec())
            } else {
                (places(&mut file, "row")?, places(&mut file, "col")?)
            };
            let data = flat(data)?;
            if rows.len() != data.len() || columns.len() != data.len() {
                return Err(bad("its rows, columns and numbers are not equally many"));
            }
            let all = rows.into_iter().zip(columns).zip(data).map(|((i, j), x)| (i, j, x));
            Sparse::from_triplets(shape, all).map_err(of_file)
        }
        "dia" => {
            fits(m)?;
            let offsets = file.read("offsets")?;
            let &[k, long] = data.shape() else {
                return Err(bad(format!("its data has the shape {:?}", data.shape())));
            };
            if offsets.shape() != [k] || !offsets.dtype().is_integer() {
                return Err(bad("its offsets are not one whole number for each diagonal"));
            }
            let (offsets, data) = (offsets.cast::<i64>()?.to_vec(), data.compact()?.to_vec());
            // (number `j` of a row of data is in column `j`, and what would be outside the matrix is not looked at)
            let mut all = Vec::new();
            for (k, &off) in offsets.iter().enumerate() {
                for (j, &x) in data[k * long..][..long].iter().enumerate().take(n) {
                    let row = (j as i64).checked_sub(off).and_then(|i| usize::try_from(i).ok()).filter(|&i| i < m);
                    if let Some(i) = row.filter(|_| x != T::default()) {
                        push(&mut all, (i, j, x))?;
                    }
                }
            }
            Sparse::from_triplets(shape, all).map_err(of_file)
        }
        "bsr" => {
            let &[blocks, r, c] = data.shape() else {
                return Err(bad(format!("its data has the shape {:?}", data.shape())));
            };
            if r == 0 || c == 0 || m % r != 0 || n % c != 0 {
                return Err(bad(format!("blocks of {r} x {c} in a matrix of {m} x {n}")));
            }
            let (starts, columns) = (places(&mut file, "indptr")?, narrow(places(&mut file, "indices")?, n / c)?);
            fits(m)?;
            // (numbers that say which block: one that is added to another would be another block)
            if starts.len() != m / r + 1 || columns.len() != blocks {
                return Err(bad("its parts do not go together"));
            }
            let good = starts[0] == 0 && starts.windows(2).all(|w| w[0] <= w[1]) && starts[m / r] == blocks;
            if !good {
                return Err(bad("its rows do not follow one another"));
            }
            let data = data.compact()?.to_vec();
            let mut long = filled(m + 1, 0)?;
            let (mut to, mut values) = (super::room(data.len())?, super::room(data.len())?);
            for i in 0..m {
                for b in starts[i / r]..starts[i / r + 1] {
                    to.extend((0..c).map(|k| columns[b] * c as u32 + k as u32));
                    values.extend_from_slice(&data[(b * r + i % r) * c..][..c]);
                }
                long[i + 1] = to.len();
            }
            Sparse::from_parts(shape, long, to, values).map_err(of_file)
        }
        _ => Err(NumError::new(ErrorKind::Unsupported, format!("a sparse matrix in the layout {layout:?}"))),
    }
}
