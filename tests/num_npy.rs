//! `.npy` and `.npz` files: headers of every kind, damaged ones, and what is written read again. Files that NumPy wrote, and NumPy reading
//! ours, are in `python/tests/test_num.py`.

use brightkiln::compress::zip::{EntryOptions, ZipLimits, ZipWriter};
use brightkiln::num::{npy, AnyArray, Array, Complex, DType};
use brightkiln::ErrorKind;
use proptest::prelude::*;

fn file(version: u8, header: &str, data: &[u8]) -> Vec<u8> {
    let mut f = b"\x93NUMPY".to_vec();
    f.extend([version, 0]);
    let n = (header.len() as u32).to_le_bytes();
    f.extend_from_slice(if version == 1 { &n[..2] } else { &n });
    f.extend_from_slice(header.as_bytes());
    f.extend_from_slice(data);
    f
}

fn kind(header: &str, data: &[u8]) -> Result<AnyArray, ErrorKind> {
    npy::read(&file(1, header, data)).map_err(|e| e.kind)
}

#[test]
fn headers() {
    let want = AnyArray::from(Array::new(&[2, 1], vec![1i16, 2]).unwrap());
    for h in [
        "{'descr': '<i2', 'fortran_order': False, 'shape': (2, 1), }  \n",
        "{\"shape\":(2,1,),\"descr\":\"i2\",\"fortran_order\":False}",
        "{'descr': '=i2', 'fortran_order': True, 'shape': (2L, 1L)}\n",
    ] {
        assert_eq!(kind(h, &[1, 0, 2, 0]).unwrap(), want, "{h}");
        assert_eq!(npy::read(&file(3, h, &[1, 0, 2, 0, 9])).unwrap(), want);
    }
    let h = "{'descr': '>i2', 'fortran_order': False, 'shape': (2, 1)}";
    assert_eq!(kind(h, &[0, 1, 0, 2]).unwrap(), want);
    let h = "{'descr': '<f8', 'fortran_order': False, 'shape': ()}";
    assert_eq!(kind(h, &1.5f64.to_le_bytes()).unwrap(), Array::scalar(1.5).into());
    // any byte but 0 is true
    let h = "{'descr': '|b1', 'fortran_order': False, 'shape': (3,)}";
    assert_eq!(kind(h, &[0, 1, 200]).unwrap(), Array::from(vec![false, true, true]).into());
    for (h, want) in [
        ("{'descr': '|O', 'fortran_order': False, 'shape': (1,)}", ErrorKind::Unsupported),
        ("{'descr': [('x', '<f4')], 'fortran_order': False, 'shape': (1,)}", ErrorKind::Unsupported),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (3,)}", ErrorKind::Decode),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (1)}", ErrorKind::Decode),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (-1,)}", ErrorKind::Decode),
        ("{'descr': '<i2', 'fortran_order': 0, 'shape': (1,)}", ErrorKind::Decode),
        ("{'descr': '<i2', 'fortran_order': False}", ErrorKind::Decode),
        ("{'descr': '<i2', 'descr': '<i2', 'fortran_order': False, 'shape': (1,)}", ErrorKind::Decode),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (1,), 'x': 1}", ErrorKind::Decode),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (1,)} + 1", ErrorKind::Decode),
        ("{'descr': '<i2", ErrorKind::Decode),
        ("", ErrorKind::Decode),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (99999999999999999999,)}", ErrorKind::Limit),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (4611686018427387904, 4)}", ErrorKind::Limit),
        ("{'descr': '<i2', 'fortran_order': False, 'shape': (4611686018427387,)}", ErrorKind::Decode),
    ] {
        assert_eq!(kind(h, &[1, 0]).unwrap_err(), want, "{h}");
    }
    assert_eq!(npy::read(&file(9, "", &[])).unwrap_err().kind, ErrorKind::Unsupported);
}

#[test]
fn archives() {
    let a = AnyArray::from(Array::from(vec![Complex::new(1.0f32, 2.0)]));
    let mut w = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    w.add("notes.txt", b"hi", &EntryOptions::default()).unwrap();
    w.add("a.npy", &npy::write(&a).unwrap(), &EntryOptions::default()).unwrap();
    w.add("b.npy", b"no array", &EntryOptions::default()).unwrap();
    let mut z = npy::Npz::from_bytes(w.finish().unwrap().into_inner(), &ZipLimits::default()).unwrap();
    assert_eq!(z.names(), ["a", "b"]);
    assert_eq!((z.read("a").unwrap(), z.read("a").unwrap().dtype()), (a.clone(), DType::C64));
    assert_eq!(z.read("b").unwrap_err().kind, ErrorKind::Decode);
    assert_eq!(z.read("notes.txt").unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(npy::write_npz(&[("x", &a), ("x", &a)], false).unwrap_err().kind, ErrorKind::Invalid);
    let dir = std::env::temp_dir().join(format!("bk-npy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (one, many) = (dir.join("a.npy"), dir.join("a.npz"));
    npy::save(&one, &a).unwrap();
    npy::save_npz(&many, &[("x", &a)], true).unwrap();
    assert_eq!(npy::load(&one).unwrap(), a);
    assert_eq!(npy::Npz::open(&many, &ZipLimits::default()).unwrap().read("x").unwrap(), a);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(npy::load(&one).unwrap_err().kind, ErrorKind::Io);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    /// A file with some bytes changed or cut off is an array or an error.
    #[test]
    fn damaged(changes in prop::collection::vec((0usize..200, any::<u8>()), 0..4), cut in 0usize..200) {
        let a = Array::new(&[3, 4], (0..12u16).collect()).unwrap();
        let mut f = npy::write(&a).unwrap();
        for (at, v) in changes {
            let n = f.len();
            f[at % n] = v;
        }
        f.truncate(f.len().min(cut + 60));
        let _ = npy::read(&f);
    }
}
