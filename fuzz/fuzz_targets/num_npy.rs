#![no_main]
//! `.npy` and `.npz` files: any bytes are an array or an error, and what is read is written and read again as the same.
use brightkiln::compress::zip::ZipLimits;
use brightkiln::num::{npy, AnyArray};
use libfuzzer_sys::fuzz_target;

fn again(a: &AnyArray) {
    let file = npy::write(a).unwrap();
    let back = npy::read(&file).unwrap();
    assert_eq!((back.dtype(), back.shape()), (a.dtype(), a.shape()));
    // (bytes, as NaN is equal to nothing)
    assert_eq!(npy::write(&back).unwrap(), file);
}

fuzz_target!(|bytes: &[u8]| {
    if let Ok(a) = npy::read(bytes) {
        again(&a);
    }
    let limits = ZipLimits { max_entry_size: 1 << 20, max_total: 1 << 22, ..ZipLimits::default() };
    if let Ok(mut z) = npy::Npz::from_bytes(bytes.to_vec(), &limits) {
        for name in z.names().to_vec() {
            if let Ok(a) = z.read(&name) {
                again(&a);
            }
        }
    }
});
