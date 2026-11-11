//! CRC-32 and Adler-32.

static CRC: [u32; 256] = crc_table();

const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

/// CRC-32 (the common reflected 0xEDB88320 polynomial, as used by gzip and PNG) of `bytes`, continuing from `crc`
/// (0 to start).
///
/// ```
/// use brightkiln::compress::crc32_update;
///
/// assert_eq!(crc32_update(0, b"123456789"), 0xCBF4_3926);
/// // pieces give the same result as the whole
/// assert_eq!(crc32_update(crc32_update(0, b"1234"), b"56789"), 0xCBF4_3926);
/// ```
pub fn crc32_update(crc: u32, bytes: &[u8]) -> u32 {
    let mut c = !crc;
    for &b in bytes {
        c = CRC[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

/// Adler-32 (as used by zlib) of `bytes`, continuing from `adler` (1 to start).
///
/// ```
/// use brightkiln::compress::adler32_update;
///
/// assert_eq!(adler32_update(1, b"Wikipedia"), 0x11E6_0398);
/// assert_eq!(adler32_update(adler32_update(1, b"Wiki"), b"pedia"), 0x11E6_0398);
/// ```
pub fn adler32_update(adler: u32, bytes: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    // 5552 is the most bytes that can be summed before b could overflow 32 bits
    let (mut a, mut b) = (adler & 0xFFFF, adler >> 16);
    for chunk in bytes.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}
