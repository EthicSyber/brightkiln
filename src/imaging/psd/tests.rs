//! The channel codecs on their edges.

use super::parse;
use super::pixels::{decode, row_bytes};
use crate::compress::{deflate_with, DeflateOptions, Format};

fn zlib(d: &[u8]) -> Vec<u8> {
    deflate_with(d, &DeflateOptions::new(Format::Zlib)).unwrap()
}

fn with(comp: u16, body: &[u8]) -> Vec<u8> {
    let mut v = comp.to_be_bytes().to_vec();
    v.extend_from_slice(body);
    v
}

#[test]
fn row_bytes_by_depth() {
    assert_eq!((row_bytes(9, 1), row_bytes(9, 8), row_bytes(9, 16), row_bytes(9, 32)), (2, 9, 18, 36));
}

#[test]
fn raw_short_and_long() {
    let p = decode(&with(0, &[1, 2, 3]), 0, 2, (2, 2), 8, false).unwrap();
    assert_eq!(p.data, [1, 2, 3, 0]);
    assert!(p.damage.is_some() && p.soft.is_none());
    let p = decode(&with(0, &[1, 2, 3, 4, 5]), 0, 2, (2, 2), 8, false).unwrap();
    assert!(p.damage.is_none() && p.soft.is_some());
    // the first planes of several: what follows is expected
    let p = decode(&with(0, &[1, 2, 3, 4, 5]), 0, 2, (1, 2), 8, false).unwrap();
    assert!(p.damage.is_none() && p.soft.is_none() && p.data == [1, 2]);
}

#[test]
fn run_length_rows() {
    // rows of 4: a repeat of 4, then a literal of 4; counts are 2 bytes (4 in PSB)
    let rows = [0xFDu8, 7, 3, 1, 2, 3, 4];
    let mut b = vec![0, 2, 0, 5];
    b.extend(rows);
    let p = decode(&with(1, &b), 0, 4, (2, 2), 8, false).unwrap();
    assert_eq!(p.data, [7, 7, 7, 7, 1, 2, 3, 4]);
    assert!(p.damage.is_none() && p.soft.is_none());
    let mut b = vec![0, 0, 0, 2, 0, 0, 0, 5];
    b.extend(rows);
    assert_eq!(decode(&with(1, &b), 0, 4, (2, 2), 8, true).unwrap().data, [7, 7, 7, 7, 1, 2, 3, 4]);
    // a row that decodes short, and one holding more than its pixels
    let p = decode(&with(1, &[0, 2, 0xFE, 1]), 0, 4, (1, 1), 8, false).unwrap();
    assert!(p.damage.is_some());
    let p = decode(&with(1, &[0, 4, 0xFD, 1, 0, 9]), 0, 4, (1, 1), 8, false).unwrap();
    assert_eq!(p.data, [1; 4]);
    assert!(p.damage.is_none() && p.soft.is_some());
    // counts cut short
    assert!(decode(&with(1, &[0]), 0, 4, (1, 1), 8, false).unwrap().damage.is_some());
}

#[test]
fn zip_with_and_without_prediction() {
    let plane: Vec<u8> = (0..24u8).map(|i| i.wrapping_mul(37)).collect();
    let p = decode(&with(2, &zlib(&plane)), 0, 6, (4, 4), 8, false).unwrap();
    assert_eq!(p.data, plane);
    // 8 bits: each row's byte differences
    let mut d = plane.clone();
    for row in d.chunks_mut(6) {
        for i in (1..6).rev() {
            row[i] = row[i].wrapping_sub(row[i - 1]);
        }
    }
    assert_eq!(decode(&with(3, &zlib(&d)), 0, 6, (4, 4), 8, false).unwrap().data, plane);
    // 16 bits: differences of big-endian samples
    let s: Vec<u16> = (0..12u16).map(|i| i.wrapping_mul(9001)).collect();
    let be: Vec<u8> = s.iter().flat_map(|v| v.to_be_bytes()).collect();
    let mut dd = Vec::new();
    for row in s.chunks(3) {
        let mut prev = 0u16;
        for &v in row {
            dd.extend(v.wrapping_sub(prev).to_be_bytes());
            prev = v;
        }
    }
    assert_eq!(decode(&with(3, &zlib(&dd)), 0, 3, (4, 4), 16, false).unwrap().data, be);
    // short, long, damaged
    assert!(decode(&with(2, &zlib(&plane[..20])), 0, 6, (4, 4), 8, false).unwrap().damage.is_some());
    let long = decode(&with(2, &zlib(&[plane.clone(), vec![1]].concat())), 0, 6, (4, 4), 8, false).unwrap();
    assert!(long.damage.is_none() && long.soft.is_some());
    assert!(decode(&with(2, &[0x78, 0x9C, 0xFF]), 0, 6, (4, 4), 8, false).unwrap().damage.is_some());
    assert!(decode(&with(3, &zlib(&plane)), 0, 6, (1, 1), 32, false).unwrap().damage.is_some());
    assert!(decode(&with(9, &[]), 0, 1, (1, 1), 8, false).is_err());
}

#[test]
fn detect_and_header() {
    assert!(parse::detect(b"8BPS\0\x01") && parse::detect(b"8BPS\0\x02") && !parse::detect(b"8BPS\0\x03"));
    assert!(!parse::detect(b"8BPS\0"));
    let mut h = b"8BPS\0\x01\0\0\0\0\0\0\0\x03\0\0\0\x02\0\0\0\x05\0\x08\0\x03".to_vec();
    let hd = parse::header(&h, false, &mut Vec::new()).unwrap();
    assert_eq!((hd.width, hd.height, hd.channels, hd.depth, hd.mode, hd.colour_channels()), (5, 2, 3, 8, 3, 3));
    h[8] = 1;
    let mut w = Vec::new();
    parse::header(&h, false, &mut w).unwrap();
    assert_eq!(w.len(), 1);
    assert!(parse::header(&h, true, &mut Vec::new()).is_err());
    h[8] = 0;
    h[13] = 2; // two channels for RGB
    assert!(parse::header(&h, false, &mut Vec::new()).is_err());
}
