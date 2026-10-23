//! The Ogg container: a file is a series of *pages*, each holding up to 255 *segments* of up to 255 bytes, and a
//! *packet* (the unit the codec cares about) is a run of full segments ended by a shorter one, which may continue across
//! pages. Every page carries a CRC, so damage is noticed.
//!
//! [`read_stream`] reads the first logical stream in a file and returns its packets. Chained files (several streams one
//! after another) are read up to the end of the first.

/// Does this look like an Ogg file?
pub fn is_ogg(data: &[u8]) -> bool {
    data.len() >= 4 && &data[0..4] == b"OggS"
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04C1_1DB7 } else { c << 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

fn crc_update(crc: u32, data: &[u8]) -> u32 {
    data.iter().fold(crc, |c, &b| (c << 8) ^ CRC_TABLE[((c >> 24) as u8 ^ b) as usize])
}

/// The checksum of a whole page, computed as if its own checksum field were zero.
pub fn page_crc(page: &[u8]) -> u32 {
    let crc = crc_update(0, &page[..22]);
    let crc = crc_update(crc, &[0, 0, 0, 0]);
    crc_update(crc, &page[26..])
}

/// One packet, and the granule position of the page it ended on if it was the last packet to end there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub data: Vec<u8>,
    pub granule: Option<i64>,
}

/// The packets of one logical stream.
#[derive(Debug)]
pub struct Stream {
    pub serial: u32,
    pub packets: Vec<Packet>,
    /// The stream's last page (the one marked "end of stream") was reached.
    pub complete: bool,
    /// Reading stopped early: the file ended in the middle of a page, or a page failed its checksum or was not a page.
    pub damaged: bool,
}

/// Read the first logical stream of an Ogg file.
pub fn read_stream(data: &[u8]) -> Result<Stream, String> {
    if !is_ogg(data) {
        return Err("not an Ogg file".to_string());
    }
    let mut pos = 0;
    let mut serial: Option<u32> = None;
    let mut packets: Vec<Packet> = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    let mut in_packet = false;
    let mut discard = false; // skipping the tail of a packet whose start we never saw
    let (mut complete, mut damaged) = (false, false);
    while pos + 27 <= data.len() {
        if &data[pos..pos + 4] != b"OggS" || data[pos + 4] != 0 {
            damaged = true;
            break;
        }
        let flags = data[pos + 5];
        let granule = i64::from_le_bytes(data[pos + 6..pos + 14].try_into().unwrap());
        let page_serial = u32::from_le_bytes(data[pos + 14..pos + 18].try_into().unwrap());
        let segments = data[pos + 26] as usize;
        let header_end = pos + 27 + segments;
        if header_end > data.len() {
            damaged = true;
            break;
        }
        let lacing = &data[pos + 27..header_end];
        let end = header_end + lacing.iter().map(|&l| l as usize).sum::<usize>();
        if end > data.len() {
            damaged = true;
            break;
        }
        let stored = u32::from_le_bytes(data[pos + 22..pos + 26].try_into().unwrap());
        if page_crc(&data[pos..end]) != stored {
            damaged = true;
            break;
        }
        match serial {
            None => {
                if flags & 2 == 0 {
                    return Err("the Ogg file does not start with a stream-start page".to_string());
                }
                serial = Some(page_serial);
            }
            Some(s) if s != page_serial => {
                pos = end; // another stream, multiplexed or chained: not ours
                continue;
            }
            _ => {}
        }
        if flags & 1 != 0 {
            if !in_packet {
                discard = true; // this page continues a packet that began on a page we do not have
            }
        } else if in_packet {
            current.clear(); // the previous packet was left unfinished
            in_packet = false;
        }
        let mut offset = header_end;
        let mut last_ended = None;
        for &len in lacing {
            let len = len as usize;
            if !discard {
                current.extend_from_slice(&data[offset..offset + len]);
                in_packet = true;
            }
            offset += len;
            if len < 255 {
                if discard {
                    discard = false;
                } else {
                    packets.push(Packet { data: std::mem::take(&mut current), granule: None });
                    last_ended = Some(packets.len() - 1);
                }
                in_packet = false;
            }
        }
        if let (Some(i), true) = (last_ended, granule != -1) {
            packets[i].granule = Some(granule);
        }
        pos = end;
        if flags & 4 != 0 {
            complete = true;
            break;
        }
    }
    if !complete && pos < data.len() {
        damaged = true; // bytes left over that are not a whole page: the file was cut off
    }
    let serial = serial.ok_or("the Ogg file holds no complete page")?;
    Ok(Stream { serial, packets, complete, damaged })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Build one page from raw segments (each at most 255 bytes; its length is its lacing value).
    pub fn page(serial: u32, flags: u8, granule: i64, segments: &[&[u8]]) -> Vec<u8> {
        let mut p = b"OggS\0".to_vec();
        p.push(flags);
        p.extend_from_slice(&granule.to_le_bytes());
        p.extend_from_slice(&serial.to_le_bytes());
        p.extend_from_slice(&0u32.to_le_bytes()); // sequence number
        p.extend_from_slice(&[0; 4]); // checksum, filled in below
        p.push(segments.len() as u8);
        p.extend(segments.iter().map(|s| s.len() as u8));
        for s in segments {
            p.extend_from_slice(s);
        }
        let crc = page_crc(&p);
        p[22..26].copy_from_slice(&crc.to_le_bytes());
        p
    }

    #[test]
    fn the_checksum_matches_the_ogg_definition() {
        // CRC-32 with polynomial 0x04C11DB7, no reflection, no final xor: the check value of "123456789" is 0x89A1897F
        assert_eq!(crc_update(0, b"123456789"), 0x89A1_897F);
    }

    #[test]
    fn a_packet_is_a_run_of_full_segments_ended_by_a_short_one() {
        let (a, b) = ([1u8; 255], [2u8; 40]);
        let file = page(7, 2, 100, &[&a, &b, &[3, 3, 3]]); // one packet of 295 bytes, and one of 3
        let s = read_stream(&file).unwrap();
        assert_eq!((s.serial, s.packets.len(), s.complete, s.damaged), (7, 2, false, false));
        assert_eq!(s.packets[0].data.len(), 295);
        assert_eq!(s.packets[1].data, vec![3, 3, 3]);
        assert_eq!(
            (s.packets[0].granule, s.packets[1].granule),
            (None, Some(100)),
            "only the last packet to end on a page gets its granule"
        );
    }

    #[test]
    fn a_packet_of_exactly_255_bytes_needs_an_empty_segment_to_end() {
        let full = [9u8; 255];
        let file = page(1, 2, 5, &[&full, &[], &[7]]);
        let s = read_stream(&file).unwrap();
        assert_eq!(s.packets.iter().map(|p| p.data.len()).collect::<Vec<_>>(), vec![255, 1]);
    }

    #[test]
    fn a_packet_can_continue_onto_the_next_page() {
        let (a, b) = ([5u8; 255], [6u8; 10]);
        let mut file = page(1, 2, -1, &[&a]); // the packet begins and does not end: no granule position
        file.extend(page(1, 1, 42, &[&b, &[8, 8]])); // flag 1: a continuation
        let s = read_stream(&file).unwrap();
        assert_eq!(s.packets.len(), 2);
        assert_eq!(s.packets[0].data.len(), 265);
        assert!(s.packets[0].data[..255].iter().all(|&x| x == 5) && s.packets[0].data[255..].iter().all(|&x| x == 6));
        assert_eq!(s.packets[1].granule, Some(42));
        assert_eq!(s.packets[0].granule, None);
    }

    #[test]
    fn other_streams_are_ignored_and_the_end_of_stream_page_ends_the_read() {
        let mut file = page(1, 2, 0, &[&[1]]);
        file.extend(page(2, 2, 0, &[&[99]])); // a second stream, interleaved
        file.extend(page(1, 4, 10, &[&[2]])); // our stream's last page
        file.extend(page(1, 0, 20, &[&[3]])); // nothing after the end is read
        let s = read_stream(&file).unwrap();
        assert_eq!(s.packets.iter().map(|p| p.data[0]).collect::<Vec<_>>(), vec![1, 2]);
        assert!(s.complete && !s.damaged);
    }

    #[test]
    fn a_damaged_page_stops_the_read_and_keeps_what_came_before() {
        let mut file = page(1, 2, 0, &[&[1]]);
        file.extend(page(1, 0, 5, &[&[2]]));
        let third = file.len();
        file.extend(page(1, 0, 9, &[&[3]]));
        file[third + 28] ^= 0x01; // damage the third page's data (its last byte)
        let s = read_stream(&file).unwrap();
        assert_eq!(s.packets.len(), 2);
        assert!(s.damaged && !s.complete);
        let cut = read_stream(&file[..third - 5]).unwrap();
        assert!(cut.damaged && cut.packets.len() == 1, "a cut page is damage, not a packet");
    }

    #[test]
    fn the_start_of_a_stream_must_be_marked() {
        assert!(read_stream(&page(1, 0, 0, &[&[1]])).unwrap_err().contains("start"));
        assert!(read_stream(b"not ogg").is_err());
        assert!(read_stream(b"OggS").unwrap_err().contains("no complete page"));
    }

    #[test]
    fn real_files_read_cleanly() {
        let data = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/tone.ogg")).unwrap();
        let s = read_stream(&data).unwrap();
        assert!(s.complete && !s.damaged && s.packets.len() > 10, "{} packets", s.packets.len());
        assert_eq!(&s.packets[0].data[..7], b"\x01vorbis");
        assert_eq!(s.packets.last().unwrap().granule, Some(11025), "the length the encoder declared");
    }

    #[test]
    fn damage_never_panics() {
        let good = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/tone.ogg")).unwrap();
        for i in (0..good.len().min(400)).step_by(3) {
            for v in [0u8, 1, 0xFF] {
                let mut d = good.clone();
                d[i] = v;
                let _ = read_stream(&d);
            }
        }
        for n in (0..good.len()).step_by(37) {
            let _ = read_stream(&good[..n]);
        }
    }
}
