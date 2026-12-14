//! MP3 (MPEG-1, MPEG-2 and MPEG-2.5 Audio Layer III) decoding, written here from the standard
//! (ISO/IEC 11172-3 and 13818-3). The only data taken from elsewhere are the Huffman tables and the synthesis window
//! (`mp3_tables.rs`, `mp3_window.rs`, both generated and checked by scripts in `scripts/`).
//!
//! What it reads: all nine sample rates (44.1/48/32, 22.05/24/16 and 11.025/12/8 kHz), mono, stereo, joint (mid/side
//! and intensity) and dual channel, constant and variable bit rates, long, short, start and stop blocks, the bit
//! reservoir, CRC-protected frames (the checksum is skipped, not checked), ID3v2 tags in front, junk between frames
//! (it looks for the next frame), and the Xing/Info/LAME tag (whose encoder delay and padding are cut off, the way
//! players do, so a file decodes to exactly the sound that was encoded).
//!
//! What it does not: Layers I and II, free-format streams (bit rate index 0), and chained or changing streams (frames
//! that differ in sample rate or channel count from the first one are skipped).
//!
//! Written from the standard but not checked against any file, because no encoder here makes them: mixed blocks, and
//! intensity stereo (MPEG-1 and MPEG-2). Everything else is checked sample for sample against ffmpeg's decode.

use super::buffer::{AudioBuffer, BK_AUDIO_MAX_SAMPLES};
use super::mp3_tables::{BIG_VALUES, COUNT1_A, COUNT1_B, LINBITS};
use super::mp3_window::SYNTH_WINDOW;
use super::source::{Source, Window};
use std::f64::consts::PI;
use std::sync::OnceLock;

/// Index order used for every per-rate table: 44100, 48000, 32000 (MPEG-1), 22050, 24000, 16000 (MPEG-2), 11025, 12000, 8000 (MPEG-2.5).
const SAMPLE_RATES: [u32; 9] = [44100, 48000, 32000, 22050, 24000, 16000, 11025, 12000, 8000];
const BITRATES_V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const BITRATES_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// Where each scalefactor band of a long block starts, per sample rate (the last entry is 576).
const LONG_BANDS: [[usize; 23]; 9] = [
    [0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 52, 62, 74, 90, 110, 134, 162, 196, 238, 288, 342, 418, 576],
    [0, 4, 8, 12, 16, 20, 24, 30, 36, 42, 50, 60, 72, 88, 106, 128, 156, 190, 230, 276, 330, 384, 576],
    [0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 54, 66, 82, 102, 126, 156, 194, 240, 296, 364, 448, 550, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 114, 136, 162, 194, 232, 278, 332, 394, 464, 540, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 12, 24, 36, 48, 60, 72, 88, 108, 132, 160, 192, 232, 280, 336, 400, 476, 566, 568, 570, 572, 574, 576],
];
/// The same for a short block (per window: the last entry is 192).
const SHORT_BANDS: [[usize; 14]; 9] = [
    [0, 4, 8, 12, 16, 22, 30, 40, 52, 66, 84, 106, 136, 192],
    [0, 4, 8, 12, 16, 22, 28, 38, 50, 64, 80, 100, 126, 192],
    [0, 4, 8, 12, 16, 22, 30, 42, 58, 78, 104, 138, 180, 192],
    [0, 4, 8, 12, 18, 24, 32, 42, 56, 74, 100, 132, 174, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 136, 180, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 134, 174, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 134, 174, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 134, 174, 192],
    [0, 8, 16, 24, 36, 52, 72, 96, 124, 160, 162, 164, 166, 192],
];
/// Extra scalefactor steps some encoders add to the upper bands (`preflag`).
const PRETAB: [i32; 22] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0];
/// MPEG-1: how many bits the first and second group of scalefactors take, by `scalefac_compress`.
const SLEN: [(u32, u32); 16] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (3, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (2, 1),
    (2, 2),
    (2, 3),
    (3, 1),
    (3, 2),
    (3, 3),
    (4, 2),
    (4, 3),
];
/// MPEG-2: how many scalefactors each of the four groups holds, by partition scheme, then by long, short and mixed blocks.
const NR_OF_SFB: [[[usize; 4]; 3]; 6] = [
    [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
    [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
    [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
    [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
    [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
    [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
];
/// The eight alias-reduction coefficients of the standard.
const ALIAS_C: [f64; 8] = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037];

// ---------------------------------------------------------------------------------------------------------------------
// frame headers

#[derive(Clone, Copy, Debug)]
struct Header {
    layer: u8,
    lsf: bool,
    rate_index: usize,
    sample_rate: u32,
    crc: bool,
    mode: u8,
    mode_ext: u8,
    frame_len: usize,
}

impl Header {
    fn channels(&self) -> usize {
        if self.mode == 3 {
            1
        } else {
            2
        }
    }
    fn granules(&self) -> usize {
        if self.lsf {
            1
        } else {
            2
        }
    }
    fn samples_per_frame(&self) -> usize {
        576 * self.granules()
    }
    fn side_info_len(&self) -> usize {
        match (self.lsf, self.channels()) {
            (false, 1) => 17,
            (false, _) => 32,
            (true, 1) => 9,
            (true, _) => 17,
        }
    }
}

/// Reads a frame header. None if it is not one, or not one this decoder can use (free format, reserved values).
/// Layers I and II come back with their `layer` so the caller can tell them from junk.
fn parse_header(b: &[u8]) -> Option<Header> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version_row = match (b[1] >> 3) & 3 {
        3 => 0,
        2 => 1,
        0 => 2,
        _ => return None,
    };
    let layer = match (b[1] >> 1) & 3 {
        1 => 3,
        2 => 2,
        3 => 1,
        _ => return None,
    };
    let bitrate_index = (b[2] >> 4) as usize;
    let rate_bits = ((b[2] >> 2) & 3) as usize;
    if bitrate_index == 0 || bitrate_index == 15 || rate_bits == 3 {
        return None;
    }
    let lsf = version_row != 0;
    let rate_index = version_row * 3 + rate_bits;
    let sample_rate = SAMPLE_RATES[rate_index];
    let kbps = if lsf { BITRATES_V2[bitrate_index] } else { BITRATES_V1[bitrate_index] };
    let padding = ((b[2] >> 1) & 1) as usize;
    let frame_len = if layer == 3 {
        (if lsf { 72_000 } else { 144_000 }) * kbps as usize / sample_rate as usize + padding
    } else {
        0
    };
    Some(Header {
        layer,
        lsf,
        rate_index,
        sample_rate,
        crc: b[1] & 1 == 0,
        mode: b[3] >> 6,
        mode_ext: (b[3] >> 4) & 3,
        frame_len,
    })
}

/// The size of an ID3v2 tag at the start of the data (header, body and footer), or 0.
fn id3v2_len(d: &[u8]) -> usize {
    if d.len() >= 10 && &d[..3] == b"ID3" && d[3] != 0xFF && d[4] != 0xFF && d[6..10].iter().all(|b| b & 0x80 == 0) {
        let body = d[6..10].iter().fold(0usize, |a, &b| (a << 7) | b as usize);
        let footer = if d[5] & 0x10 != 0 { 10 } else { 0 };
        10 + body + footer
    } else {
        0
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// bits

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    overrun: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        BitReader { data, pos, overrun: false }
    }
    fn bit(&mut self) -> u32 {
        let byte = self.pos >> 3;
        let v = if let Some(&b) = self.data.get(byte) {
            ((b >> (7 - (self.pos & 7))) & 1) as u32
        } else {
            self.overrun = true;
            0
        };
        self.pos += 1;
        v
    }
    fn read(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit();
        }
        v
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// tables built once

struct Tree {
    nodes: Vec<[i32; 2]>,
}

impl Tree {
    fn build(codes: impl Iterator<Item = (u8, u32, u32)>) -> Tree {
        let mut nodes = vec![[0i32; 2]];
        for (len, bits, value) in codes {
            let mut n = 0usize;
            for i in (0..len).rev() {
                let b = ((bits >> i) & 1) as usize;
                if i == 0 {
                    nodes[n][b] = -(value as i32) - 1;
                } else {
                    if nodes[n][b] == 0 {
                        nodes.push([0, 0]);
                        nodes[n][b] = (nodes.len() - 1) as i32;
                    }
                    n = nodes[n][b] as usize;
                }
            }
        }
        Tree { nodes }
    }
    /// The value of the next code in the bits, or None if the bits are not a code of this table.
    fn decode(&self, br: &mut BitReader) -> Option<u32> {
        let mut n = 0usize;
        loop {
            let next = self.nodes[n][br.bit() as usize];
            if next < 0 {
                return Some((-next - 1) as u32);
            }
            if next == 0 || br.overrun {
                return None;
            }
            n = next as usize;
        }
    }
}

struct Tables {
    big: Vec<Tree>,
    count1: [Tree; 2],
    pow43: Vec<f32>,
    cos36: [[f32; 18]; 36],
    cos12: [[f32; 6]; 12],
    win_long: [[f32; 36]; 4],
    win_short: [f32; 12],
    matrix: [[f32; 32]; 64],
    window: [f32; 512],
    alias_cs: [f32; 8],
    alias_ca: [f32; 8],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let big = BIG_VALUES
            .iter()
            .map(|t| Tree::build(t.iter().map(|&(len, code, x, y)| (len, code, ((x as u32) << 4) | y as u32))))
            .collect();
        let quad = |t: &[(u8, u32, [u8; 4]); 16]| {
            Tree::build(t.iter().map(|&(len, code, v)| {
                (len, code, ((v[0] as u32) << 3) | ((v[1] as u32) << 2) | ((v[2] as u32) << 1) | v[3] as u32)
            }))
        };
        let mut cos36 = [[0f32; 18]; 36];
        for (i, row) in cos36.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = (PI / 72.0 * (2 * i + 1 + 18) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let mut cos12 = [[0f32; 6]; 12];
        for (i, row) in cos12.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = (PI / 24.0 * (2 * i + 1 + 6) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let mut win_long = [[0f32; 36]; 4];
        let sine = |i: usize| (PI / 36.0 * (i as f64 + 0.5)).sin() as f32;
        let small = |j: usize| (PI / 12.0 * (j as f64 + 0.5)).sin() as f32;
        for (i, v) in win_long[0].iter_mut().enumerate() {
            *v = sine(i);
        }
        for (i, v) in win_long[1].iter_mut().enumerate() {
            *v = match i {
                0..=17 => sine(i),
                18..=23 => 1.0,
                24..=29 => small(i - 18),
                _ => 0.0,
            };
        }
        for (i, v) in win_long[3].iter_mut().enumerate() {
            *v = match i {
                0..=5 => 0.0,
                6..=11 => small(i - 6),
                12..=17 => 1.0,
                _ => sine(i),
            };
        }
        let mut win_short = [0f32; 12];
        for (i, v) in win_short.iter_mut().enumerate() {
            *v = (PI / 12.0 * (i as f64 + 0.5)).sin() as f32;
        }
        let mut matrix = [[0f32; 32]; 64];
        for (i, row) in matrix.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = (((16 + i) * (2 * k + 1)) as f64 * PI / 64.0).cos() as f32;
            }
        }
        let mut window = [0f32; 512];
        for (w, &d) in window.iter_mut().zip(SYNTH_WINDOW.iter()) {
            *w = d as f32 / 65536.0;
        }
        let mut alias_cs = [0f32; 8];
        let mut alias_ca = [0f32; 8];
        for i in 0..8 {
            let s = (1.0 + ALIAS_C[i] * ALIAS_C[i]).sqrt();
            alias_cs[i] = (1.0 / s) as f32;
            alias_ca[i] = (ALIAS_C[i] / s) as f32;
        }
        Tables {
            big,
            count1: [quad(&COUNT1_A), quad(&COUNT1_B)],
            pow43: (0..8207).map(|n| (n as f64).powf(4.0 / 3.0) as f32).collect(),
            cos36,
            cos12,
            win_long,
            win_short,
            matrix,
            window,
            alias_cs,
            alias_ca,
        }
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// side information

#[derive(Clone, Copy, Default, Debug)]
struct Granule {
    part2_3_length: usize,
    big_values: usize,
    global_gain: i32,
    scalefac_compress: usize,
    window_switching: bool,
    block_type: u8,
    mixed: bool,
    table_select: [usize; 3],
    subblock_gain: [i32; 3],
    region0_count: usize,
    region1_count: usize,
    preflag: bool,
    scalefac_scale: bool,
    count1table: usize,
}

struct SideInfo {
    main_data_begin: usize,
    scfsi: [[bool; 4]; 2],
    gr: [[Granule; 2]; 2],
}

fn parse_side_info(data: &[u8], h: &Header) -> SideInfo {
    let mut br = BitReader::new(data, 0);
    let nch = h.channels();
    let mut si = SideInfo { main_data_begin: 0, scfsi: [[false; 4]; 2], gr: [[Granule::default(); 2]; 2] };
    if h.lsf {
        si.main_data_begin = br.read(8) as usize;
        br.read(if nch == 1 { 1 } else { 2 });
    } else {
        si.main_data_begin = br.read(9) as usize;
        br.read(if nch == 1 { 5 } else { 3 });
        for scfsi in si.scfsi.iter_mut().take(nch) {
            for s in scfsi.iter_mut() {
                *s = br.bit() == 1;
            }
        }
    }
    for granules in si.gr.iter_mut().take(h.granules()) {
        for slot in granules.iter_mut().take(nch) {
            let mut g = Granule {
                part2_3_length: br.read(12) as usize,
                big_values: br.read(9) as usize,
                global_gain: br.read(8) as i32,
                scalefac_compress: br.read(if h.lsf { 9 } else { 4 }) as usize,
                ..Granule::default()
            };
            g.window_switching = br.bit() == 1;
            if g.window_switching {
                g.block_type = br.read(2) as u8;
                g.mixed = br.bit() == 1;
                for t in g.table_select.iter_mut().take(2) {
                    *t = br.read(5) as usize;
                }
                for w in g.subblock_gain.iter_mut() {
                    *w = br.read(3) as i32;
                }
            } else {
                for t in g.table_select.iter_mut() {
                    *t = br.read(5) as usize;
                }
                g.region0_count = br.read(4) as usize;
                g.region1_count = br.read(3) as usize;
            }
            if !h.lsf {
                g.preflag = br.bit() == 1;
            }
            g.scalefac_scale = br.bit() == 1;
            g.count1table = br.bit() as usize;
            *slot = g;
        }
    }
    si
}

// ---------------------------------------------------------------------------------------------------------------------
// scalefactors

#[derive(Clone, Copy)]
struct Scalefac {
    l: [i32; 23],
    s: [[i32; 3]; 13],
}

impl Scalefac {
    fn zero() -> Self {
        Scalefac { l: [0; 23], s: [[0; 3]; 13] }
    }
}

fn read_scalefactors_mpeg1(
    br: &mut BitReader,
    g: &Granule,
    scfsi: [bool; 4],
    first: &Scalefac,
    gr: usize,
    sf: &mut Scalefac,
) {
    let (s1, s2) = SLEN[g.scalefac_compress & 15];
    if g.block_type == 2 && g.window_switching {
        let long_bands = if g.mixed { 8 } else { 0 };
        for l in sf.l.iter_mut().take(long_bands) {
            *l = br.read(s1) as i32;
        }
        for (sfb, s) in sf.s.iter_mut().enumerate().take(12).skip(if g.mixed { 3 } else { 0 }) {
            let n = if sfb < 6 { s1 } else { s2 };
            for w in s.iter_mut() {
                *w = br.read(n) as i32;
            }
        }
    } else {
        const GROUPS: [(usize, usize); 4] = [(0, 6), (6, 11), (11, 16), (16, 21)];
        for (i, &(a, b)) in GROUPS.iter().enumerate() {
            let n = if i < 2 { s1 } else { s2 };
            for sfb in a..b {
                sf.l[sfb] = if gr == 1 && scfsi[i] { first.l[sfb] } else { br.read(n) as i32 };
            }
        }
    }
}

/// MPEG-2/2.5: from `scalefac_compress`, how many bits each of the four groups of scalefactors takes, which of the six
/// partition schemes it is, and whether the upper bands get the `preflag` boost (the bit does not exist in this version).
/// `intensity_right` is the right channel of an intensity-stereo frame, which uses its own three schemes.
fn lsf_slen(sc: usize, intensity_right: bool) -> ([usize; 4], usize, bool) {
    if intensity_right {
        let v = sc >> 1;
        if v < 180 {
            ([v / 36, (v % 36) / 6, (v % 36) % 6, 0], 3, false)
        } else if v < 244 {
            let v = v - 180;
            ([(v & 63) >> 4, (v & 15) >> 2, v & 3, 0], 4, false)
        } else {
            let v = v - 244;
            ([v / 3, v % 3, 0, 0], 5, false)
        }
    } else if sc < 400 {
        ([(sc >> 4) / 5, (sc >> 4) % 5, (sc & 15) >> 2, sc & 3], 0, false)
    } else if sc < 500 {
        let v = sc - 400;
        ([(v >> 2) / 5, (v >> 2) % 5, v & 3, 0], 1, false)
    } else {
        let v = sc - 500;
        ([v / 3, v % 3, 0, 0], 2, true)
    }
}

/// MPEG-2/2.5. Reads the scalefactors; returns whether `preflag` applies, and which scheme and block class were used.
fn read_scalefactors_lsf(
    br: &mut BitReader,
    g: &Granule,
    intensity_right: bool,
    sf: &mut Scalefac,
) -> (bool, usize, usize) {
    let (slen, scheme, preflag) = lsf_slen(g.scalefac_compress, intensity_right);
    let class = if g.window_switching && g.block_type == 2 {
        if g.mixed {
            2
        } else {
            1
        }
    } else {
        0
    };
    let mut n = 0usize;
    for (p, &count) in NR_OF_SFB[scheme][class].iter().enumerate() {
        for _ in 0..count {
            let v = br.read(slen[p] as u32) as i32;
            match class {
                0 => {
                    if n < 22 {
                        sf.l[n] = v
                    }
                }
                1 => {
                    if n / 3 < 12 {
                        sf.s[n / 3][n % 3] = v
                    }
                }
                _ => {
                    if n < 6 {
                        sf.l[n] = v
                    } else if 3 + (n - 6) / 3 < 12 {
                        sf.s[3 + (n - 6) / 3][(n - 6) % 3] = v
                    }
                }
            }
            n += 1;
        }
    }
    (preflag, scheme, class)
}

// ---------------------------------------------------------------------------------------------------------------------
// the Huffman-coded spectrum

/// Reads the quantised spectrum of one granule of one channel into `is`, in transmitted order.
/// `end_bit` is where this channel's bits stop. Returns None if the bits are damaged.
fn read_spectrum(
    br: &mut BitReader,
    g: &Granule,
    rate_index: usize,
    end_bit: usize,
    is: &mut [i32; 576],
) -> Option<()> {
    let t = tables();
    let edges = &LONG_BANDS[rate_index];
    let bv2 = (g.big_values * 2).min(576);
    let (r1, r2) = if g.window_switching {
        (if g.block_type == 2 { 3 * SHORT_BANDS[rate_index][3] } else { edges[8] }, 576)
    } else {
        (edges[(g.region0_count + 1).min(22)], edges[(g.region0_count + g.region1_count + 2).min(22)])
    };
    for (region, &(a, b)) in [(0, r1), (r1, r2), (r2, 576)].iter().enumerate() {
        let table = g.table_select[region];
        let (a, b) = (a.min(bv2), b.min(bv2));
        if table == 0 {
            continue;
        }
        let linbits = LINBITS[table] as u32;
        for k in (a..b).step_by(2) {
            let v = t.big[table].decode(br)?;
            let (mut x, mut y) = ((v >> 4) as i32, (v & 15) as i32);
            if x == 15 && linbits > 0 {
                x += br.read(linbits) as i32;
            }
            if x != 0 && br.bit() == 1 {
                x = -x;
            }
            if y == 15 && linbits > 0 {
                y += br.read(linbits) as i32;
            }
            if y != 0 && br.bit() == 1 {
                y = -y;
            }
            is[k] = x;
            is[k + 1] = y;
            if br.pos > end_bit || br.overrun {
                return None;
            }
        }
    }
    let quad = &t.count1[g.count1table & 1];
    let mut k = bv2;
    while k + 4 <= 576 && br.pos < end_bit {
        let v = quad.decode(br)?;
        let mut vals = [(v >> 3) & 1, (v >> 2) & 1, (v >> 1) & 1, v & 1].map(|b| b as i32);
        for x in vals.iter_mut() {
            if *x != 0 && br.bit() == 1 {
                *x = -*x;
            }
        }
        if br.pos > end_bit {
            break; // the last quad does not fit: it is padding
        }
        is[k..k + 4].copy_from_slice(&vals);
        k += 4;
    }
    if br.overrun {
        None
    } else {
        Some(())
    }
}

/// Turns the quantised numbers into spectral values (still in transmitted order).
fn requantize(g: &Granule, sf: &Scalefac, rate_index: usize, is: &[i32; 576], xr: &mut [f32; 576]) {
    let t = tables();
    let mult = 2 * (1 + g.scalefac_scale as i32);
    let scale = |exp_q4: i32| (2f64).powf(exp_q4 as f64 / 4.0) as f32;
    let put = |xr: &mut [f32; 576], range: std::ops::Range<usize>, s: f32| {
        for i in range {
            let v = is[i];
            if v != 0 {
                let m = t.pow43[(v.unsigned_abs() as usize).min(8206)] * s;
                xr[i] = if v < 0 { -m } else { m };
            }
        }
    };
    let long_edges = &LONG_BANDS[rate_index];
    let short_edges = &SHORT_BANDS[rate_index];
    let short = g.window_switching && g.block_type == 2;
    let long_end = if short && g.mixed {
        long_edges.iter().position(|&e| e == 36).unwrap_or(8)
    } else if short {
        0
    } else {
        22
    };
    for sfb in 0..long_end {
        let pre = if g.preflag { PRETAB[sfb] } else { 0 };
        put(xr, long_edges[sfb]..long_edges[sfb + 1], scale(g.global_gain - 210 - mult * (sf.l[sfb] + pre)));
    }
    if short {
        for sfb in (if g.mixed { 3 } else { 0 })..13 {
            let width = short_edges[sfb + 1] - short_edges[sfb];
            for w in 0..3 {
                let start = 3 * short_edges[sfb] + w * width;
                put(
                    xr,
                    start..start + width,
                    scale(g.global_gain - 210 - 8 * g.subblock_gain[w] - mult * sf.s[sfb][w]),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// stereo

/// Mid/side and intensity stereo, applied to the two channels' spectra in transmitted order.
fn joint_stereo(
    h: &Header,
    g: [&Granule; 2],
    sf_right: &Scalefac,
    intensity_scale: usize,
    xr: &mut [[f32; 576]; 2],
    stats: &mut Stats,
) {
    let ms = h.mode == 1 && h.mode_ext & 2 != 0;
    let intensity = h.mode == 1 && h.mode_ext & 1 != 0;
    if !ms && !intensity {
        return;
    }
    // (left factor, right factor) of intensity stereo for a band's scalefactor value, or None if the band is not intensity coded
    let factors = |pos: i32| -> Option<(f32, f32)> {
        if !h.lsf {
            if (0..7).contains(&pos) {
                let ratio = (pos as f64 * PI / 12.0).tan();
                Some(((ratio / (1.0 + ratio)) as f32, (1.0 / (1.0 + ratio)) as f32))
            } else {
                None
            }
        } else if (0..16).contains(&pos) {
            let base = (2f64).powf(-(intensity_scale as f64 + 1.0) / 4.0);
            let f = base.powi((pos + 1) / 2) as f32;
            Some(if pos == 0 {
                (1.0, 1.0)
            } else if pos & 1 == 1 {
                (f, 1.0)
            } else {
                (1.0, f)
            })
        } else {
            None
        }
    };
    let rate = h.rate_index;
    let mid_side = |xr: &mut [[f32; 576]; 2], i: usize| {
        let (m, s) = (xr[0][i], xr[1][i]);
        xr[0][i] = (m + s) * std::f32::consts::FRAC_1_SQRT_2;
        xr[1][i] = (m - s) * std::f32::consts::FRAC_1_SQRT_2;
    };
    let short = g[0].window_switching && g[0].block_type == 2;
    let long_edges = &LONG_BANDS[rate];
    let short_edges = &SHORT_BANDS[rate];
    // the long part: every band of a long block, or the first bands of a mixed block
    let long_bands = if short {
        if g[0].mixed {
            long_edges.iter().position(|&e| e == 36).unwrap_or(8)
        } else {
            0
        }
    } else {
        22
    };
    if long_bands > 0 {
        let last = (0..long_edges[long_bands]).rev().find(|&i| xr[1][i] != 0.0);
        let first_intensity = if intensity {
            last.map_or(0, |l| (0..long_bands).find(|&b| long_edges[b + 1] > l).map_or(long_bands, |b| b + 1))
        } else {
            long_bands
        };
        for sfb in 0..long_bands {
            let pos = if sfb >= 21 { sf_right.l[20] } else { sf_right.l[sfb] };
            let f = if intensity && sfb >= first_intensity { factors(pos) } else { None };
            for i in long_edges[sfb]..long_edges[sfb + 1] {
                if let Some((kl, kr)) = f {
                    let v = xr[0][i];
                    xr[0][i] = v * kl;
                    xr[1][i] = v * kr;
                    stats.intensity_bands += 1;
                } else if ms {
                    mid_side(xr, i);
                }
            }
        }
    }
    if short {
        for w in 0..3 {
            let index = |sfb: usize, k: usize| {
                let width = short_edges[sfb + 1] - short_edges[sfb];
                3 * short_edges[sfb] + w * width + k
            };
            let first = if g[0].mixed { 3 } else { 0 };
            let last_band = (first..13)
                .rev()
                .find(|&sfb| (0..short_edges[sfb + 1] - short_edges[sfb]).any(|k| xr[1][index(sfb, k)] != 0.0));
            let first_intensity = if intensity { last_band.map_or(first, |b| b + 1) } else { 13 };
            for sfb in first..13 {
                let pos = if sfb >= 12 { sf_right.s[11][w] } else { sf_right.s[sfb][w] };
                let f = if intensity && sfb >= first_intensity { factors(pos) } else { None };
                for k in 0..short_edges[sfb + 1] - short_edges[sfb] {
                    let i = index(sfb, k);
                    if let Some((kl, kr)) = f {
                        let v = xr[0][i];
                        xr[0][i] = v * kl;
                        xr[1][i] = v * kr;
                        stats.intensity_bands += 1;
                    } else if ms {
                        mid_side(xr, i);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// from the spectrum to subband samples

/// Short blocks: puts the transmitted order (per band: window 0, window 1, window 2) into the order the transform wants
/// (per subband: the 6 values of window 0, then of window 1, then of window 2).
fn reorder_short(g: &Granule, rate_index: usize, xr: &[f32; 576]) -> [f32; 576] {
    let edges = &SHORT_BANDS[rate_index];
    let mut y = [0f32; 576];
    let first = if g.mixed { 3 } else { 0 };
    if g.mixed {
        y[..36].copy_from_slice(&xr[..36]);
    }
    for sfb in first..13 {
        let width = edges[sfb + 1] - edges[sfb];
        for w in 0..3 {
            for k in 0..width {
                let f = edges[sfb] + k;
                y[(f / 6) * 18 + w * 6 + f % 6] = xr[3 * edges[sfb] + w * width + k];
            }
        }
    }
    y
}

fn alias_reduction(x: &mut [f32; 576], boundaries: usize) {
    let t = tables();
    for sb in 1..=boundaries {
        for i in 0..8 {
            let (a, b) = (x[18 * sb - 1 - i], x[18 * sb + i]);
            x[18 * sb - 1 - i] = a * t.alias_cs[i] - b * t.alias_ca[i];
            x[18 * sb + i] = b * t.alias_cs[i] + a * t.alias_ca[i];
        }
    }
}

/// The inverse MDCT of all 32 subbands, windowed and overlapped with the previous granule's second half.
/// Output: `out[sb][t]`, the 18 time slots of each subband, with the frequency inversion already applied.
fn imdct(g: &Granule, x: &[f32; 576], overlap: &mut [[f32; 18]; 32], out: &mut [[f32; 18]; 32]) {
    let t = tables();
    let short = g.window_switching && g.block_type == 2;
    for sb in 0..32 {
        let c = &x[sb * 18..sb * 18 + 18];
        let mut y = [0f32; 36];
        if short && !(g.mixed && sb < 2) {
            for w in 0..3 {
                for i in 0..12 {
                    let mut s = 0f32;
                    for k in 0..6 {
                        s += c[w * 6 + k] * t.cos12[i][k];
                    }
                    y[6 + 6 * w + i] += s * t.win_short[i];
                }
            }
        } else {
            let window = &t.win_long[if short { 0 } else { g.block_type as usize }];
            for (i, yi) in y.iter_mut().enumerate() {
                let mut s = 0f32;
                for (&ck, &cs) in c.iter().zip(t.cos36[i].iter()) {
                    s += ck * cs;
                }
                *yi = s * window[i];
            }
        }
        for i in 0..18 {
            let v = y[i] + overlap[sb][i];
            overlap[sb][i] = y[18 + i];
            out[sb][i] = if sb & 1 == 1 && i & 1 == 1 { -v } else { v };
        }
    }
}

/// The polyphase synthesis filter bank: 18 time slots of 32 subband samples become 576 samples.
fn synthesize(v: &mut [f32; 1024], sub: &[[f32; 18]; 32], out: &mut [f32]) {
    let t = tables();
    for slot in 0..18 {
        v.copy_within(0..960, 64);
        for (vi, row) in v.iter_mut().zip(t.matrix.iter()) {
            let mut s = 0f32;
            for (&m, band) in row.iter().zip(sub.iter()) {
                s += m * band[slot];
            }
            *vi = s;
        }
        for j in 0..32 {
            let mut s = 0f32;
            for a in 0..8 {
                s += v[a * 128 + j] * t.window[a * 64 + j];
                s += v[a * 128 + 96 + j] * t.window[a * 64 + 32 + j];
            }
            out[slot * 32 + j] = s;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the decoder

/// What a decode used, so tests can show their files exercise each path (the fields are read by the tests only).
#[derive(Default, Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct Stats {
    pub frames: usize,
    pub granules: usize,
    pub block_types: [usize; 4],
    pub mixed_blocks: usize,
    pub ms_frames: usize,
    pub intensity_frames: usize,
    pub intensity_bands: usize,
    pub scfsi_used: usize,
    /// MPEG-2/2.5: how many granules used each scalefactor scheme (rows) in long, short and mixed blocks (columns).
    pub lsf_schemes: [[usize; 3]; 6],
    pub preflag: usize,
    pub scalefac_scale: usize,
    pub count1_table_b: usize,
    pub escapes: usize,
    pub reservoir_frames: usize,
    pub damaged_granules: usize,
    pub missing_reservoir: usize,
    pub skipped_bytes: usize,
}

struct Decoder {
    reservoir: Vec<u8>,
    overlap: [[[f32; 18]; 32]; 2],
    synth: [[f32; 1024]; 2],
}

impl Decoder {
    fn new() -> Self {
        Decoder { reservoir: Vec::new(), overlap: [[[0.0; 18]; 32]; 2], synth: [[0.0; 1024]; 2] }
    }

    /// Decodes one frame, appending its samples (interleaved) to `out`.
    fn frame(&mut self, h: &Header, frame: &[u8], out: &mut Vec<f32>, stats: &mut Stats) {
        let nch = h.channels();
        let start = out.len();
        out.resize(start + h.samples_per_frame() * nch, 0.0);
        let si_at = 4 + if h.crc { 2 } else { 0 };
        let main_at = si_at + h.side_info_len();
        if frame.len() < main_at {
            stats.damaged_granules += h.granules() * nch;
            return;
        }
        let si = parse_side_info(&frame[si_at..main_at], h);
        let main = &frame[main_at..];
        // the bit reservoir: this frame's data may start in the unused bytes of earlier frames
        let enough = si.main_data_begin <= self.reservoir.len();
        let mut data = Vec::with_capacity(si.main_data_begin + main.len());
        if enough {
            data.extend_from_slice(&self.reservoir[self.reservoir.len() - si.main_data_begin..]);
        } else {
            stats.missing_reservoir += 1;
        }
        data.extend_from_slice(main);
        self.reservoir.extend_from_slice(main);
        if self.reservoir.len() > 511 {
            self.reservoir.drain(..self.reservoir.len() - 511);
        }
        if si.main_data_begin > 0 {
            stats.reservoir_frames += 1;
        }
        if !enough {
            return; // the bytes this frame needs were never seen: silence
        }

        let mut bit_start = 0usize;
        let mut first_sf = [Scalefac::zero(); 2];
        for gr in 0..h.granules() {
            stats.granules += 1;
            let mut xr = [[0f32; 576]; 2];
            let mut sfs = [Scalefac::zero(); 2];
            let mut intensity_scale = 0;
            for ch in 0..nch {
                let g = &si.gr[gr][ch];
                let end_bit = bit_start + g.part2_3_length;
                let mut br = BitReader::new(&data, bit_start);
                bit_start = end_bit;
                let mut g_used = *g;
                let intensity_right = h.mode == 1 && h.mode_ext & 1 != 0 && ch == 1;
                if h.lsf {
                    let (preflag, scheme, class) = read_scalefactors_lsf(&mut br, g, intensity_right, &mut sfs[ch]);
                    g_used.preflag = preflag;
                    stats.lsf_schemes[scheme][class] += 1;
                    if ch == 1 {
                        intensity_scale = g.scalefac_compress & 1;
                    }
                } else {
                    read_scalefactors_mpeg1(&mut br, g, si.scfsi[ch], &first_sf[ch], gr, &mut sfs[ch]);
                    if gr == 0 {
                        first_sf[ch] = sfs[ch];
                    }
                    stats.scfsi_used += (gr == 1 && si.scfsi[ch].iter().any(|&b| b)) as usize;
                }
                let mut is = [0i32; 576];
                if br.pos > end_bit
                    || br.overrun
                    || read_spectrum(&mut br, &g_used, h.rate_index, end_bit, &mut is).is_none()
                {
                    stats.damaged_granules += 1;
                    is = [0; 576];
                }
                stats.block_types[g.block_type as usize & 3] += 1;
                stats.mixed_blocks += (g.window_switching && g.block_type == 2 && g.mixed) as usize;
                stats.preflag += g_used.preflag as usize;
                stats.scalefac_scale += g.scalefac_scale as usize;
                stats.count1_table_b += g.count1table;
                stats.escapes += is.iter().filter(|v| v.unsigned_abs() >= 15).count().min(1);
                requantize(&g_used, &sfs[ch], h.rate_index, &is, &mut xr[ch]);
            }
            if nch == 2 {
                if h.mode == 1 && h.mode_ext & 2 != 0 {
                    stats.ms_frames += 1;
                }
                if h.mode == 1 && h.mode_ext & 1 != 0 {
                    stats.intensity_frames += 1;
                }
                joint_stereo(h, [&si.gr[gr][0], &si.gr[gr][1]], &sfs[1], intensity_scale, &mut xr, stats);
            }
            for ch in 0..nch {
                let g = &si.gr[gr][ch];
                let short = g.window_switching && g.block_type == 2;
                let mut x = if short { reorder_short(g, h.rate_index, &xr[ch]) } else { xr[ch] };
                if !short {
                    alias_reduction(&mut x, 31);
                } else if g.mixed {
                    alias_reduction(&mut x, 1);
                }
                let mut sub = [[0f32; 18]; 32];
                imdct(g, &x, &mut self.overlap[ch], &mut sub);
                let mut pcm = [0f32; 576];
                synthesize(&mut self.synth[ch], &sub, &mut pcm);
                for (i, &s) in pcm.iter().enumerate() {
                    out[start + (gr * 576 + i) * nch + ch] = s;
                }
            }
        }
    }
}

/// What a Xing, Info or VBRI frame says about the stream.
struct InfoTag {
    frames: Option<u32>,
    delay: usize,
    padding: usize,
}

/// If this frame is a Xing/Info/VBRI header rather than audio, what it says.
fn info_tag(h: &Header, frame: &[u8]) -> Option<InfoTag> {
    let at = 4 + if h.crc { 2 } else { 0 } + h.side_info_len();
    if frame.len() >= 4 + 32 + 4 && &frame[36..40] == b"VBRI" {
        return Some(InfoTag {
            frames: frame.get(50..54).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            delay: 0,
            padding: 0,
        });
    }
    let tag = frame.get(at..at + 4)?;
    if tag != b"Xing" && tag != b"Info" {
        return None;
    }
    let flags = u32::from_be_bytes(frame.get(at + 4..at + 8)?.try_into().ok()?);
    let mut p = at + 8;
    let mut frames = None;
    if flags & 1 != 0 {
        frames = Some(u32::from_be_bytes(frame.get(p..p + 4)?.try_into().ok()?));
        p += 4;
    }
    if flags & 2 != 0 {
        p += 4;
    }
    if flags & 4 != 0 {
        p += 100;
    }
    if flags & 8 != 0 {
        p += 4;
    }
    // the LAME extension: 9 bytes of encoder name, then 12 bytes later, 3 bytes holding the delay and padding (12 bits each)
    let (mut delay, mut padding) = (0, 0);
    if let Some(ext) = frame.get(p..p + 24) {
        if ext[..4].iter().all(|b| b.is_ascii_graphic() || *b == b' ') && ext[..4] != [0; 4] {
            delay = ((ext[21] as usize) << 4) | (ext[22] as usize >> 4);
            padding = (((ext[22] & 15) as usize) << 8) | ext[23] as usize;
        }
    }
    Some(InfoTag { frames, delay, padding })
}

/// Whether a frame header at `at` can be trusted: it parses, fits in the data and agrees with the stream (`want`). While
/// looking for the start of a stream, or after losing it (`look_ahead`), the next frame must parse and agree too, which
/// keeps bytes that merely look like a header from being taken for one.
fn trusted(data: &[u8], at: usize, want: Option<&Header>, look_ahead: bool) -> Option<Header> {
    let h = parse_header(data.get(at..at + 4)?)?;
    if h.layer != 3 || at + h.frame_len > data.len() {
        return None;
    }
    if let Some(w) = want {
        if h.sample_rate != w.sample_rate || h.channels() != w.channels() || h.lsf != w.lsf {
            return None;
        }
    }
    let next = at + h.frame_len;
    if look_ahead && next + 4 <= data.len() {
        let n = parse_header(&data[next..next + 4])?;
        if n.layer != 3 || n.sample_rate != h.sample_rate || n.lsf != h.lsf {
            return None;
        }
    }
    Some(h)
}

/// Decodes an MP3 file (the whole file in memory).
pub fn decode_mp3(data: &[u8]) -> Result<AudioBuffer, super::AudioError> {
    decode_mp3_text(data).map_err(super::AudioError::decode)
}

pub(crate) fn decode_mp3_text(data: &[u8]) -> Result<AudioBuffer, String> {
    decode_with_stats(data).map(|(b, _)| b)
}

pub(crate) fn decode_with_stats(data: &[u8]) -> Result<(AudioBuffer, Stats), String> {
    let mut stats = Stats::default();
    // ID3v2 tags in front (some files carry more than one, one right after the other)
    let mut tag_end = 0;
    loop {
        let n = id3v2_len(&data[tag_end..]);
        if n == 0 {
            break;
        }
        tag_end = (tag_end + n).min(data.len());
    }
    let mut pos = tag_end;
    // the first frame: the first place where headers line up
    let mut stream: Option<Header> = None;
    let mut saw_other_layer = false;
    while pos + 4 <= data.len() {
        if pos % 65536 == 0 {
            super::cancel::check()?;
        }
        if let Some(h) = trusted(data, pos, None, true) {
            stream = Some(h);
            break;
        }
        if let Some(h) = parse_header(&data[pos..]) {
            saw_other_layer |= h.layer != 3;
        }
        pos += 1;
    }
    let first = stream.ok_or_else(|| {
        if saw_other_layer {
            "this MPEG audio file is Layer I or II, which is not supported (only Layer III, MP3)".to_string()
        } else {
            "no MP3 frames found".to_string()
        }
    })?;
    stats.skipped_bytes += pos - tag_end;
    let nch = first.channels();
    let mut dec = Decoder::new();
    let mut samples: Vec<f32> = Vec::new();
    let mut info: Option<InfoTag> = None;
    let mut first_frame = true;
    let mut in_sync = true;
    while pos + 4 <= data.len() {
        super::cancel::check()?;
        let h = match trusted(data, pos, Some(&first), !in_sync) {
            Some(h) => {
                in_sync = true;
                h
            }
            None => {
                in_sync = false;
                pos += 1;
                stats.skipped_bytes += 1;
                continue;
            }
        };
        let frame = &data[pos..pos + h.frame_len];
        pos += h.frame_len;
        if first_frame {
            first_frame = false;
            if let Some(tag) = info_tag(&h, frame) {
                info = Some(tag);
                continue; // not audio
            }
        }
        if (samples.len() + h.samples_per_frame() * nch) > BK_AUDIO_MAX_SAMPLES {
            return Err("that is too much audio".to_string());
        }
        stats.frames += 1;
        dec.frame(&h, frame, &mut samples, &mut stats);
    }
    if stats.frames == 0 {
        return Err("the MP3 file holds no audio".to_string());
    }
    let total = samples.len() / nch;
    // gapless: cut the encoder's delay (and the decoder's own 529 samples) from the start, the padding from the end
    let (skip, end) = match &info {
        Some(tag) if tag.delay > 0 || tag.padding > 0 => {
            let start = (tag.delay + 529).min(total);
            let frames = tag.frames.map_or(stats.frames, |f| f as usize).min(stats.frames);
            let end = (frames * first.samples_per_frame()).saturating_sub(tag.padding).saturating_add(529).min(total);
            (start, end.max(start))
        }
        _ => (0, total),
    };
    let samples = samples[skip * nch..end * nch].to_vec();
    Ok((AudioBuffer::from_samples(first.sample_rate, nch as u16, samples).map_err(|e| e.message)?, stats))
}

/// The farthest a frame header and the next one can reach: the longest frame (1441 bytes) and four more.
const FRAME_REACH: usize = 2048;

/// Reads an MP3 stream a frame at a time, from a file or from memory, giving exactly what [`decode_mp3`] gives.
pub(crate) struct Mp3Stream<S: Source> {
    win: Window<S>,
    first: Header,
    info: Option<InfoTag>,
    /// Where the walk through the frames is, whether it is in step with the frames, and whether the next frame found is
    /// the stream's first (which may be an information frame rather than audio).
    pos: u64,
    in_sync: bool,
    first_frame: bool,
    /// Where the walk starts for the first audio frame (after any information frame).
    audio_start: u64,
    /// The next audio frame's number, and where each audio frame found so far is (its offset, and the length of its
    /// main data, which is what goes into the bit reservoir).
    frame_no: u64,
    index: Vec<(u64, u32)>,
    dec: Decoder,
    stats: Stats,
    /// Decoded frames not given out yet: `pending` starts at decoded frame `pending_at`.
    pending: Vec<f32>,
    pending_at: u64,
    ended: bool,
}

impl<S: Source> Mp3Stream<S> {
    pub fn open(mut win: Window<S>) -> Result<Self, String> {
        let len = win.len();
        // ID3v2 tags in front (some files carry more than one, one right after the other)
        let mut tag_end = 0u64;
        loop {
            let n = id3v2_len(win.get(tag_end, 10)?) as u64;
            if n == 0 {
                break;
            }
            tag_end = (tag_end + n).min(len);
        }
        let mut pos = tag_end;
        let mut stream: Option<Header> = None;
        let mut saw_other_layer = false;
        while pos + 4 <= len {
            if pos % 65536 == 0 {
                super::cancel::check()?;
            }
            let d = win.get(pos, FRAME_REACH)?;
            if let Some(h) = trusted(d, 0, None, true) {
                stream = Some(h);
                break;
            }
            if let Some(h) = parse_header(d) {
                saw_other_layer |= h.layer != 3;
            }
            pos += 1;
        }
        let first = stream.ok_or_else(|| {
            if saw_other_layer {
                "this MPEG audio file is Layer I or II, which is not supported (only Layer III, MP3)".to_string()
            } else {
                "no MP3 frames found".to_string()
            }
        })?;
        let mut s = Mp3Stream {
            win,
            first,
            info: None,
            pos,
            in_sync: true,
            first_frame: true,
            audio_start: pos,
            frame_no: 0,
            index: Vec::new(),
            dec: Decoder::new(),
            stats: Stats::default(),
            pending: Vec::new(),
            pending_at: 0,
            ended: false,
        };
        // the first frame may be an information frame (Xing, Info, VBRI): read it now, so the trimming is known
        if let Some((h, at)) = s.next_frame()? {
            let frame = s.win.get(at, h.frame_len)?.to_vec();
            if let Some(tag) = info_tag(&h, &frame) {
                s.info = Some(tag);
            } else {
                s.pos = at; // it is audio: read it again as such
            }
        }
        s.audio_start = s.pos;
        Ok(s)
    }

    pub fn sample_rate(&self) -> u32 {
        self.first.sample_rate
    }

    pub fn channels(&self) -> usize {
        self.first.channels()
    }

    fn spf(&self) -> u64 {
        self.first.samples_per_frame() as u64
    }

    /// Decoded frames cut from the start (the encoder's delay and the decoder's own), when the file says to cut.
    fn skip(&self) -> u64 {
        match &self.info {
            Some(tag) if tag.delay > 0 || tag.padding > 0 => (tag.delay + 529) as u64,
            _ => 0,
        }
    }

    /// How many decoded frames may be given out when `count` audio frames have been decoded (all of them, at the end).
    fn limit(&self, count: u64, at_end: bool) -> u64 {
        let total = count * self.spf();
        match &self.info {
            Some(tag) if tag.delay > 0 || tag.padding > 0 => {
                let frames = tag.frames.map_or(count, |f| (f as u64).min(count));
                let end = (frames * self.spf()).saturating_sub(tag.padding as u64).saturating_add(529).min(total);
                let start = (self.skip()).min(total);
                if at_end {
                    end.max(start)
                } else {
                    end
                }
            }
            _ => total,
        }
    }

    /// The length when the file says it (an information frame with the frame count and the encoder's padding).
    pub fn total(&self) -> Option<u64> {
        let tag = self.info.as_ref()?;
        let frames = tag.frames? as u64;
        let all = frames * self.spf();
        let skip = if tag.delay > 0 || tag.padding > 0 { self.skip() } else { 0 };
        let end = if tag.delay > 0 || tag.padding > 0 {
            all.saturating_sub(tag.padding as u64).saturating_add(529).min(all)
        } else {
            all
        };
        Some(end.saturating_sub(skip.min(all)))
    }

    /// The next frame the walk finds: its header and where it is. The walk moves past it.
    fn next_frame(&mut self) -> Result<Option<(Header, u64)>, String> {
        let len = self.win.len();
        while self.pos + 4 <= len {
            let look = !self.in_sync;
            let d = self.win.get(self.pos, FRAME_REACH)?;
            match trusted(d, 0, Some(&self.first), look) {
                Some(h) => {
                    self.in_sync = true;
                    let at = self.pos;
                    self.pos += h.frame_len as u64;
                    if self.first_frame {
                        self.first_frame = false;
                    }
                    return Ok(Some((h, at)));
                }
                None => {
                    self.in_sync = false;
                    self.pos += 1;
                    self.stats.skipped_bytes += 1;
                }
            }
        }
        Ok(None)
    }

    fn main_len(h: &Header) -> u32 {
        let main_at = 4 + if h.crc { 2 } else { 0 } + h.side_info_len();
        h.frame_len.saturating_sub(main_at) as u32
    }

    /// Decodes the next audio frame into `pending`. Ok(false) at the end.
    fn decode_next(&mut self, keep: bool) -> Result<bool, String> {
        let Some((h, at)) = self.next_frame()? else { return Ok(false) };
        if self.frame_no == self.index.len() as u64 {
            self.index.push((at, Self::main_len(&h)));
        }
        let frame = self.win.get(at, h.frame_len)?.to_vec();
        self.stats.frames += 1;
        self.frame_no += 1;
        if keep {
            self.dec.frame(&h, &frame, &mut self.pending, &mut self.stats);
        } else {
            let mut scratch = Vec::new();
            self.dec.frame(&h, &frame, &mut scratch, &mut self.stats);
        }
        Ok(true)
    }

    /// Appends the next frames to `out`. Ok(false) at the end.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let nch = self.channels();
        loop {
            if self.ended {
                return Ok(false);
            }
            let more = self.decode_next(true)?;
            if !more {
                self.ended = true;
                if self.frame_no == 0 {
                    return Err("the MP3 file holds no audio".to_string());
                }
            }
            let limit = self.limit(self.frame_no, !more);
            let skip = self.skip();
            let held = (self.pending.len() / nch) as u64;
            // drop what comes before the start, give out what is known to be before the end
            let from = skip.max(self.pending_at);
            let to = limit.min(self.pending_at + held);
            let given = if to > from {
                let a = (from - self.pending_at) as usize * nch;
                let b = (to - self.pending_at) as usize * nch;
                out.extend_from_slice(&self.pending[a..b]);
                true
            } else {
                false
            };
            let drop_to = to.max(from.min(self.pending_at + held)).max(self.pending_at);
            let drop = ((drop_to - self.pending_at) as usize * nch).min(self.pending.len());
            self.pending.drain(..drop);
            self.pending_at += (drop / nch) as u64;
            if given || !more {
                return Ok(given || !self.ended);
            }
        }
    }

    /// Goes to output frame `target` (or the end). Returns the output frame it really went to (at or before `target`;
    /// the caller skips the rest).
    pub fn seek(&mut self, target: u64) -> Result<u64, String> {
        let spf = self.spf();
        let skip = self.skip();
        let decoded = target + skip;
        let f = decoded / spf;
        // find the frame, walking on from the last one indexed if need be
        if (self.index.len() as u64) <= f {
            self.in_sync = true;
            match self.index.last() {
                Some(&(at, _)) => {
                    self.pos = at;
                    self.next_frame()?; // the last frame indexed: the walk carries on after it
                }
                None => self.pos = self.audio_start,
            }
            while (self.index.len() as u64) <= f {
                super::cancel::check()?;
                let Some((h, at)) = self.next_frame()? else { break };
                self.index.push((at, Self::main_len(&h)));
            }
        }
        self.dec = Decoder::new();
        self.pending.clear();
        self.ended = false;
        self.first_frame = false;
        self.in_sync = true;
        if (self.index.len() as u64) <= f {
            // past the end: everything has been walked
            self.pos = self.win.len();
            self.frame_no = self.index.len() as u64;
            self.pending_at = self.frame_no * spf;
            self.ended = true;
            let end = self.limit(self.frame_no, true);
            return Ok(end.saturating_sub(skip));
        }
        // start a few frames early, so the bit reservoir, the overlap and the filter bank are what they would be
        let prime_from = f.saturating_sub(3);
        let mut b = prime_from;
        let mut bytes = 0u64;
        while b > 0 && bytes < 600 {
            b -= 1;
            bytes += self.index[b as usize].1 as u64;
        }
        self.pos = self.index[b as usize].0;
        self.frame_no = b;
        while self.frame_no < f {
            if !self.decode_next(false)? {
                break;
            }
        }
        self.pending_at = self.frame_no * spf;
        Ok((self.pending_at.max(skip)) - skip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::decode_wav;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/assets/audio/mp3/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// Largest difference between our decode and ffmpeg's, and what was compared.
    fn compare(name: &str) -> (f32, usize, Stats) {
        let (ours, stats) = decode_with_stats(&fixture(&format!("{name}.mp3"))).unwrap();
        let reference = decode_wav(&fixture(&format!("{name}.ref.wav"))).unwrap();
        assert_eq!(ours.sample_rate(), reference.sample_rate(), "{name}: sample rate");
        assert_eq!(ours.channels(), reference.channels(), "{name}: channels");
        assert_eq!(ours.frames(), reference.frames(), "{name}: length");
        let worst = ours.samples().iter().zip(reference.samples()).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        (worst, ours.frames(), stats)
    }

    const NAMES: [&str; 17] = [
        "m1_44_st_128",
        "m1_44_st_independent",
        "m1_44_st_320",
        "m1_44_st_vbr0",
        "m1_44_st_vbr9",
        "m1_44_st_id3",
        "m1_44_st_xing",
        "m1_44_mono_64",
        "m1_44_st_48",
        "m1_48_st_160",
        "m1_32_st_96",
        "m2_22_st_64",
        "m2_24_mono_48",
        "m2_16_mono_32",
        "m25_11_mono_24",
        "m25_12_mono_24",
        "m25_8_mono_16",
    ];

    fn feature_totals() -> Stats {
        let mut t = Stats::default();
        for name in NAMES {
            let s = compare(name).2;
            for k in 0..4 {
                t.block_types[k] += s.block_types[k];
            }
            t.mixed_blocks += s.mixed_blocks;
            t.ms_frames += s.ms_frames;
            t.intensity_frames += s.intensity_frames;
            t.scfsi_used += s.scfsi_used;
            for (a, b) in t.lsf_schemes.iter_mut().zip(s.lsf_schemes) {
                for (x, y) in a.iter_mut().zip(b) {
                    *x += y;
                }
            }
            t.preflag += s.preflag;
            t.scalefac_scale += s.scalefac_scale;
            t.count1_table_b += s.count1_table_b;
            t.escapes += s.escapes;
            t.reservoir_frames += s.reservoir_frames;
            t.damaged_granules += s.damaged_granules;
            t.missing_reservoir += s.missing_reservoir;
            t.skipped_bytes += s.skipped_bytes;
        }
        t
    }

    #[test]
    fn every_file_decodes_to_what_ffmpeg_decodes() {
        for name in NAMES {
            let (worst, frames, _) = compare(name);
            eprintln!("{name:24} {frames:6} frames, worst difference from ffmpeg {worst:.2e}");
            assert!(worst < 1e-5, "{name}: differs from ffmpeg by {worst}");
        }
    }

    /// The agreement above only means something if the files go through every path of the decoder.
    #[test]
    fn the_test_files_use_every_path_that_is_checked() {
        let t = feature_totals();
        eprintln!("{t:?}");
        assert!(t.block_types.iter().all(|&n| n > 0), "long, start, short and stop blocks: {:?}", t.block_types);
        assert!(t.ms_frames > 0 && t.scfsi_used > 0 && t.preflag > 0 && t.scalefac_scale > 0, "{t:?}");
        assert!(t.count1_table_b > 0 && t.escapes > 0 && t.reservoir_frames > 0, "{t:?}");
        assert_eq!(
            (t.damaged_granules, t.missing_reservoir, t.skipped_bytes),
            (0, 0, 0),
            "clean files decode without a hitch"
        );
        // not covered by any file (no encoder here writes them); the docs say so
        assert_eq!((t.mixed_blocks, t.intensity_frames), (0, 0));
        // MPEG-2: only scalefactor scheme 0 occurs in files an encoder made; the others are checked by the two tests below
        assert!(t.lsf_schemes[0][0] > 0 && t.lsf_schemes[0][1] > 0, "{:?}", t.lsf_schemes);
        assert!(t.lsf_schemes[1..].iter().flatten().all(|&n| n == 0), "{:?}", t.lsf_schemes);
        for name in NAMES {
            let s = compare(name).2;
            assert!(s.block_types[2] > 0, "{name} has no short blocks, which are the part most sample rates differ in");
        }
    }

    #[test]
    fn the_files_the_old_tests_use_decode_like_ffmpeg_too() {
        for (mp3, reference) in [("tone.mp3", "reference_mp3.wav"), ("stereo_44k.mp3", "reference_stereo_mp3.wav")] {
            let base = format!("{}/tests/assets/audio/", env!("CARGO_MANIFEST_DIR"));
            let ours = crate::audio::decode::decode(&std::fs::read(format!("{base}{mp3}")).unwrap()).unwrap();
            let want = decode_wav(&std::fs::read(format!("{base}{reference}")).unwrap()).unwrap();
            assert_eq!(
                (ours.sample_rate(), ours.channels(), ours.frames()),
                (want.sample_rate(), want.channels(), want.frames()),
                "{mp3}"
            );
            let worst = ours.samples().iter().zip(want.samples()).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            assert!(worst < 1e-5, "{mp3}: {worst}");
        }
    }

    #[test]
    fn the_encoders_padding_is_cut_off_only_when_the_file_says_so() {
        // with a Xing/LAME header: exactly the encoded length. Without: every frame's samples.
        let with = decode_mp3(&fixture("m1_44_st_xing.mp3")).unwrap();
        let without = decode_mp3(&fixture("m1_44_st_128.mp3")).unwrap();
        assert_eq!(with.frames(), 17640);
        assert_eq!(without.frames(), 17 * 1152);
        assert_eq!(0.40 * 44100.0, 17640.0, "the sound that was encoded was 0.40 s long");
    }

    #[test]
    fn an_id3_tag_in_front_changes_nothing() {
        let plain = decode_mp3(&fixture("m1_44_st_128.mp3")).unwrap();
        let tagged_file = fixture("m1_44_st_id3.mp3");
        assert_eq!(&tagged_file[..3], b"ID3");
        assert_eq!(decode_mp3(&tagged_file).unwrap(), plain);
        // a tag with a footer, and a second tag after the first
        let mut footer = b"ID3\x04\x00\x10\x00\x00\x00\x05hello".to_vec();
        footer.extend_from_slice(b"3DI\x04\x00\x10\x00\x00\x00\x05");
        footer.extend_from_slice(&fixture("m1_44_st_128.mp3"));
        let (decoded, stats) = decode_with_stats(&footer).unwrap();
        assert_eq!(decoded, plain);
        assert_eq!(stats.skipped_bytes, 0, "the tag, its footer included, is skipped as a tag and not as junk");
    }

    #[test]
    fn junk_before_and_between_frames_is_skipped() {
        let file = fixture("m1_44_st_128.mp3");
        let plain = decode_mp3(&file).unwrap();
        let good = file[id3v2_len(&file)..].to_vec(); // the frames, without the tag
        let junk: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 200) as u8).collect();
        assert!(junk.iter().all(|&b| b != 0xFF));
        let mut before = junk.clone();
        before.extend_from_slice(&good);
        assert_eq!(decode_mp3(&before).unwrap(), plain, "junk in front");
        // junk between two frames: the frames themselves are in the same order, so the bit reservoir still lines up.
        // (The padding bit makes frame sizes differ, so find the real boundary by walking the frames.)
        let mut at = 0;
        for _ in 0..5 {
            at += parse_header(&good[at..]).unwrap().frame_len;
        }
        let mut between = good[..at].to_vec();
        between.extend_from_slice(&junk);
        between.extend_from_slice(&good[at..]);
        assert_eq!(decode_mp3(&between).unwrap(), plain, "junk between frames");
        // junk that contains something that looks like a frame header (same sample rate and mode as the stream) but is not one
        let mut fake_junk = junk[..300].to_vec();
        fake_junk.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        fake_junk.extend_from_slice(&junk[..600]);
        let mut fooled = good[..at].to_vec();
        fooled.extend_from_slice(&fake_junk);
        fooled.extend_from_slice(&good[at..]);
        assert_eq!(decode_mp3(&fooled).unwrap(), plain, "a fake header in the junk is not taken for a frame");
    }

    #[test]
    fn crc_protected_frames_are_read_past() {
        // No encoder here writes the checksum, so build a stream that has it. Every frame moves to the next bit rate up
        // (so it has room) and gets two bytes after its header. The zeros that fill the larger frame go exactly where
        // the next frame's data begins, so every frame's data stays in one piece and no back-pointer changes.
        let file = fixture("m1_44_st_48.mp3");
        let frames = &file[id3v2_len(&file)..];
        let mut list = Vec::new(); // (frame start, header, region start, region length, back-pointer)
        let (mut at, mut start, mut data) = (0, 0usize, Vec::new());
        while at + 4 <= frames.len() {
            let h = parse_header(&frames[at..]).unwrap();
            let side = parse_side_info(&frames[at + 4..at + 4 + h.side_info_len()], &h);
            let region = &frames[at + 4 + h.side_info_len()..at + h.frame_len];
            list.push((at, h, start, region.len(), side.main_data_begin));
            data.extend_from_slice(region);
            start += region.len();
            at += h.frame_len;
        }
        let headers: Vec<[u8; 4]> = list
            .iter()
            .map(|&(at, ..)| {
                [
                    frames[at],
                    frames[at + 1] & 0xFE,
                    (frames[at + 2] & 0x0F) | (((frames[at + 2] >> 4) + 1) << 4),
                    frames[at + 3],
                ]
            })
            .collect();
        let extra: Vec<usize> = list
            .iter()
            .zip(&headers)
            .map(|(&(_, h, ..), hd)| parse_header(hd).unwrap().frame_len - h.frame_len - 2)
            .collect();
        // the new data: before the byte where frame i+1's data begins, frame i's zeros (the last frame's go at the end)
        let mut new_data = Vec::new();
        let mut copied = 0;
        for i in 0..list.len() {
            let insert_at = if i + 1 < list.len() { list[i + 1].2 - list[i + 1].4 } else { data.len() };
            assert!(
                insert_at >= list[i].2 && insert_at <= data.len(),
                "frame {} starts before frame {} does",
                i + 1,
                i
            );
            new_data.extend_from_slice(&data[copied..insert_at]);
            new_data.resize(new_data.len() + extra[i], 0);
            copied = insert_at;
        }
        let mut stream = Vec::new();
        let mut region_at = 0;
        for (i, &(at, h, _, region_len, _)) in list.iter().enumerate() {
            stream.extend_from_slice(&headers[i]);
            stream.extend_from_slice(&[0x12, 0x34]); // the checksum (not checked, so any value)
            stream.extend_from_slice(&frames[at + 4..at + 4 + h.side_info_len()]);
            stream.extend_from_slice(&new_data[region_at..region_at + region_len + extra[i]]);
            region_at += region_len + extra[i];
            assert_eq!(
                stream.len() - (stream.len() - 6 - h.side_info_len() - region_len - extra[i]),
                parse_header(&headers[i]).unwrap().frame_len
            );
        }
        assert!(parse_header(&stream).unwrap().crc);
        let (ours, stats) = decode_with_stats(&stream).unwrap();
        assert_eq!((stats.damaged_granules, stats.skipped_bytes), (0, 0));
        assert_eq!(ours, decode_mp3(&file).unwrap(), "the frames with a checksum decode to the same sound");
        assert!(stats.reservoir_frames > 5, "the test needs frames that use the bit reservoir");
    }

    #[test]
    fn a_file_cut_short_decodes_what_is_there() {
        let good = fixture("m1_44_st_128.mp3");
        let full = decode_mp3(&good).unwrap();
        for cut in [good.len() - 1, good.len() - 200, good.len() / 2, 3000] {
            let part = decode_mp3(&good[..cut]).unwrap();
            assert!(part.frames() < full.frames() && part.frames() % 1152 == 0);
            assert_eq!(
                part.samples(),
                &full.samples()[..part.samples().len()],
                "what is there is decoded exactly as in the whole file"
            );
        }
    }

    #[test]
    fn a_stream_that_starts_in_the_middle_does_not_panic_and_recovers() {
        // frames that need bytes from frames that are missing come out silent; once enough has been seen they decode again
        let file = fixture("m1_44_st_128.mp3");
        let good = file[id3v2_len(&file)..].to_vec();
        let mut at = 0;
        for _ in 3..6 {
            at += parse_header(&good[at..]).unwrap().frame_len;
        }
        let (buffer, stats) = decode_with_stats(&good[at..]).unwrap();
        assert!(stats.missing_reservoir > 0 || stats.reservoir_frames == 0, "{stats:?}");
        assert_eq!(buffer.frames() % 1152, 0);
        let full = decode_mp3(&good).unwrap();
        let tail = &full.samples()[full.samples().len() - 2 * 1152 * 2..];
        let ours = &buffer.samples()[buffer.samples().len() - 2 * 1152 * 2..];
        let worst = tail.iter().zip(ours).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(worst < 1e-3, "the last frames decode normally once the reservoir has refilled: {worst}");
    }

    #[test]
    fn damaged_files_never_panic() {
        for name in ["m1_44_st_128", "m2_22_st_64", "m25_8_mono_16", "m1_44_st_320"] {
            let good = fixture(&format!("{name}.mp3"));
            let mut seed = 0x1234_5678u32;
            let mut rand = move || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed
            };
            for _ in 0..300 {
                let mut bad = good.clone();
                for _ in 0..(1 + rand() % 12) {
                    let i = rand() as usize % bad.len();
                    bad[i] = rand() as u8;
                }
                if let Ok(b) = decode_mp3(&bad) {
                    assert!(
                        b.samples().iter().all(|s| s.is_finite()),
                        "{name}: a damaged file produced NaN or infinity"
                    );
                }
            }
            for n in (0..good.len()).step_by(97) {
                let _ = decode_mp3(&good[..n]);
            }
        }
    }

    #[test]
    fn things_that_are_not_mp3_say_so() {
        assert!(decode_mp3(&[]).unwrap_err().message.contains("no MP3 frames"));
        assert!(decode_mp3(&[0x55; 5000]).unwrap_err().message.contains("no MP3 frames"));
        // a Layer II header (0xFFFD: MPEG-1, layer 2) repeated
        let layer2: Vec<u8> = [0xFF, 0xFD, 0x90, 0x64].repeat(400);
        assert!(decode_mp3(&layer2).unwrap_err().message.contains("Layer I or II"));
        // free format (bit rate index 0) is refused rather than guessed at
        let free: Vec<u8> = [0xFF, 0xFB, 0x00, 0x64].repeat(400);
        assert!(decode_mp3(&free).is_err());
    }

    #[test]
    fn headers_say_what_the_standard_says() {
        let h = parse_header(&[0xFF, 0xFB, 0x90, 0x64]).unwrap(); // MPEG-1 layer 3, 128 kbit/s, 44.1 kHz, joint stereo
        assert_eq!(
            (h.sample_rate, h.frame_len, h.channels(), h.granules(), h.crc, h.lsf),
            (44100, 417, 2, 2, false, false)
        );
        let padded = parse_header(&[0xFF, 0xFB, 0x92, 0x64]).unwrap();
        assert_eq!(padded.frame_len, 418);
        let h = parse_header(&[0xFF, 0xF3, 0x80, 0xC4]).unwrap(); // MPEG-2 layer 3, 64 kbit/s, 22.05 kHz, mono
        assert_eq!((h.sample_rate, h.frame_len, h.channels(), h.granules(), h.lsf), (22050, 208, 1, 1, true));
        let h = parse_header(&[0xFF, 0xE3, 0x80, 0xC4]).unwrap(); // MPEG-2.5, 11.025 kHz
        assert_eq!(h.sample_rate, 11025);
        assert!(parse_header(&[0xFF, 0xFA, 0x90, 0x64]).unwrap().crc, "protection bit 0 means a checksum follows");
        for bad in [
            [0xFF, 0xEB, 0x90, 0x64],
            [0xFF, 0xF9, 0x90, 0x64],
            [0xFF, 0xFB, 0xF0, 0x64],
            [0xFF, 0xFB, 0x9C, 0x64],
            [0xFE, 0xFB, 0x90, 0x64],
        ] {
            assert!(parse_header(&bad).is_none(), "{bad:x?}");
        }
        assert_eq!((id3v2_len(b"ID3\x03\x00\x00\x00\x00\x02\x01"), id3v2_len(b"ID3")), (10 + 257, 0));
    }

    #[test]
    fn every_huffman_code_decodes_to_its_own_value() {
        let t = tables();
        for (n, codes) in BIG_VALUES.iter().enumerate() {
            for &(len, code, x, y) in codes.iter() {
                let bytes = (code << (32 - len as u32)).to_be_bytes();
                let mut br = BitReader::new(&bytes, 0);
                assert_eq!(t.big[n].decode(&mut br), Some(((x as u32) << 4) | y as u32), "table {n} code {code:b}");
                assert_eq!(br.pos, len as usize, "table {n} code {code:b} consumed the wrong number of bits");
            }
        }
        for (n, codes) in [COUNT1_A, COUNT1_B].iter().enumerate() {
            for &(len, code, v) in codes.iter() {
                let bytes = (code << (32 - len as u32)).to_be_bytes();
                let mut br = BitReader::new(&bytes, 0);
                let want = ((v[0] as u32) << 3) | ((v[1] as u32) << 2) | ((v[2] as u32) << 1) | v[3] as u32;
                assert_eq!(t.count1[n].decode(&mut br), Some(want));
                assert_eq!(br.pos, len as usize);
            }
        }
    }

    #[test]
    fn the_scalefactor_bands_tile_a_granule_exactly() {
        for r in 0..9 {
            assert!(
                LONG_BANDS[r].windows(2).all(|w| w[0] < w[1]) && LONG_BANDS[r][22] == 576,
                "long bands at {}",
                SAMPLE_RATES[r]
            );
            assert!(
                SHORT_BANDS[r].windows(2).all(|w| w[0] < w[1]) && SHORT_BANDS[r][13] == 192,
                "short bands at {}",
                SAMPLE_RATES[r]
            );
            assert!(LONG_BANDS[r].contains(&36), "a mixed block needs a long band edge at 36 at {}", SAMPLE_RATES[r]);
        }
    }

    #[test]
    fn the_synthesis_window_matches_what_the_standard_says_of_it() {
        let w = &tables().window;
        assert_eq!((SYNTH_WINDOW[0], SYNTH_WINDOW[256], SYNTH_WINDOW[1]), (0, 75038, -1));
        assert!((w[256] - 1.144_989).abs() < 1e-6);
        for i in 1..512 {
            let mirror = if i % 64 == 0 { w[i] } else { -w[i] };
            assert_eq!(w[512 - i], mirror, "window symmetry at {i}");
        }
    }

    /// MPEG-2 scalefactor widths, derived a second way: `scalefac_compress` as a number in a mixed-radix system whose
    /// digits are the four widths, one system per scheme (5x5x4x4 = 400 values, 5x5x4x1 = 100, 4x3x1x1 = 12, then for the
    /// right channel of intensity stereo 5x6x6x1 = 180, 4x4x4x1 = 64, 4x3x1x1 = 12).
    fn lsf_slen_by_radix(sc: usize, intensity_right: bool) -> ([usize; 4], usize) {
        const RADIX: [[usize; 4]; 6] =
            [[5, 5, 4, 4], [5, 5, 4, 1], [4, 3, 1, 1], [5, 6, 6, 1], [4, 4, 4, 1], [4, 3, 1, 1]];
        let (mut rest, mut scheme) = if intensity_right { (sc >> 1, 3) } else { (sc, 0) };
        loop {
            let radix = RADIX[scheme];
            let size: usize = radix.iter().product();
            if rest < size || scheme == if intensity_right { 5 } else { 2 } {
                let mut digits = [0; 4];
                let mut weight = 1;
                for i in (0..4).rev() {
                    digits[i] = (rest / weight) % radix[i];
                    weight *= radix[i];
                }
                return (digits, scheme);
            }
            rest -= size;
            scheme += 1;
        }
    }

    #[test]
    fn mpeg2_scalefactor_widths_agree_with_the_mixed_radix_reading_for_every_value() {
        for sc in 0..512 {
            for intensity in [false, true] {
                let (slen, scheme, preflag) = lsf_slen(sc, intensity);
                assert_eq!(
                    (slen, scheme),
                    lsf_slen_by_radix(sc, intensity),
                    "scalefac_compress {sc}, intensity {intensity}"
                );
                assert_eq!(preflag, !intensity && sc >= 500, "preflag at {sc}");
            }
        }
    }

    #[test]
    fn mpeg2_scalefactor_partitions_agree_with_the_reference_decoder_tables() {
        // The reference decoder (minimp3, public domain) stores them as [long, mixed, short] rows of seven groups of four;
        // its first group is not one of the six schemes, the other six are schemes 0..=5.
        const LONG: [usize; 28] =
            [6, 5, 5, 5, 6, 5, 5, 5, 6, 5, 7, 3, 11, 10, 0, 0, 7, 7, 7, 0, 6, 6, 6, 3, 8, 8, 5, 0];
        const MIXED: [usize; 28] =
            [8, 9, 6, 12, 6, 9, 9, 9, 6, 9, 12, 6, 15, 18, 0, 0, 6, 15, 12, 0, 6, 12, 9, 6, 6, 18, 9, 0];
        const SHORT: [usize; 28] =
            [9, 9, 6, 12, 9, 9, 9, 9, 9, 9, 12, 6, 18, 18, 0, 0, 12, 12, 12, 0, 12, 9, 9, 6, 15, 12, 9, 0];
        for scheme in 0..6 {
            for (class, rows) in [(0, &LONG), (2, &MIXED), (1, &SHORT)] {
                assert_eq!(
                    NR_OF_SFB[scheme][class][..],
                    rows[(scheme + 1) * 4..(scheme + 2) * 4],
                    "scheme {scheme}, class {class}"
                );
            }
            // every scheme covers every band exactly once
            for (class, total) in [(0, 21), (1, 36), (2, 33)] {
                assert_eq!(NR_OF_SFB[scheme][class].iter().sum::<usize>(), total);
            }
        }
    }
}
