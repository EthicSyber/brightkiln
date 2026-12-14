//! Ogg Vorbis decoding, from the Vorbis I specification.
//!
//! A Vorbis stream is three header packets (identification, comments, setup) followed by audio packets. The setup
//! header defines the codebooks (Huffman codes, some of which also describe vectors of numbers), the *floors* (a coarse
//! curve of the spectrum's envelope), the *residues* (the fine detail left over), the channel *mappings* and the *modes*.
//! Each audio packet is one block of 64 to 8192 samples: its floors and residues are decoded, multiplied together, put
//! through an inverse MDCT, windowed, and overlapped with the previous block.
//!
//! Supported: everything libvorbis produces (floor type 1, all three residue types, channel coupling, both block sizes,
//! 1 to 8 channels). Not supported: floor type 0 (an old low-bitrate scheme libvorbis never writes) and chained streams
//! (only the first stream in a file is read). Channels are returned in the standard WAV order, not Vorbis's own.

use super::buffer::{
    AudioBuffer, BK_AUDIO_MAX_CHANNELS, BK_AUDIO_MAX_SAMPLES, BK_AUDIO_MAX_SAMPLE_RATE, BK_AUDIO_MIN_SAMPLE_RATE,
};
use super::ogg;
use super::source::{Source, Window};
use std::f64::consts::PI;

const LEAF: u32 = 0x8000_0000;
const MAX_ENTRIES: usize = 1 << 20;
const MAX_BOOK_FLOATS: usize = 1 << 22;
const MAX_TOTAL_BOOK_FLOATS: usize = 1 << 24;
const TREE_WORK_LIMIT: i64 = 50_000_000;

/// The number of bits needed to hold `x` (0 for 0).
fn ilog(x: u32) -> u32 {
    32 - x.leading_zeros()
}

/// Reads bits least significant first, as Vorbis packs them. Reading past the end gives zeros and sets `eop`.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    eop: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0, eop: false }
    }

    fn read(&mut self, n: u32) -> u32 {
        let (mut value, mut got) = (0u64, 0u32);
        while got < n {
            let byte = self.pos / 8;
            if byte >= self.data.len() {
                self.eop = true;
                self.pos += (n - got) as usize;
                break;
            }
            let offset = (self.pos % 8) as u32;
            let take = (8 - offset).min(n - got);
            let bits = ((self.data[byte] >> offset) as u64) & ((1u64 << take) - 1);
            value |= bits << got;
            got += take;
            self.pos += take as usize;
        }
        value as u32
    }

    fn bit(&mut self) -> bool {
        self.read(1) == 1
    }
}

/// Vorbis's own 32-bit float format (used for codebook value ranges).
fn float32_unpack(x: u32) -> f32 {
    let mantissa = (x & 0x1f_ffff) as f64;
    let exponent = ((x & 0x7fe0_0000) >> 21) as i32;
    let value = mantissa * ((exponent - 788) as f64).exp2();
    (if x & 0x8000_0000 != 0 { -value } else { value }) as f32
}

/// The largest whole number `r` with `r` to the power `dims` at most `entries`.
fn lookup1_values(entries: usize, dims: usize) -> usize {
    let power = |base: usize| -> u128 {
        let mut p: u128 = 1;
        for _ in 0..dims {
            p = p.saturating_mul(base as u128);
            if p > entries as u128 {
                return u128::MAX;
            }
        }
        p
    };
    let mut r = (entries as f64).powf(1.0 / dims as f64).floor() as usize;
    while power(r + 1) <= entries as u128 {
        r += 1;
    }
    while r > 0 && power(r) > entries as u128 {
        r -= 1;
    }
    r
}

// ------------------------------------------------------------------------------------------------ codebooks

struct Codebook {
    dims: usize,
    nodes: Vec<[u32; 2]>,
    /// A codebook with exactly one used entry has no real tree: (entry, code length).
    single: Option<(u32, u32)>,
    /// `dims` numbers for each entry, or empty if the book only gives entry numbers.
    vectors: Vec<f32>,
}

impl Codebook {
    fn decode(&self, r: &mut Reader) -> Option<usize> {
        if let Some((entry, len)) = self.single {
            for _ in 0..len {
                r.bit();
            }
            return if r.eop { None } else { Some(entry as usize) };
        }
        let mut node = 0usize;
        loop {
            let bit = r.bit() as usize;
            if r.eop {
                return None;
            }
            let child = self.nodes[node][bit];
            if child == 0 {
                return None;
            }
            if child & LEAF != 0 {
                return Some((child & !LEAF) as usize);
            }
            node = child as usize;
        }
    }

    fn vector(&self, entry: usize) -> Option<&[f32]> {
        self.vectors.get(entry * self.dims..(entry + 1) * self.dims)
    }
}

/// Put `entry` at the leftmost free spot of depth `len`. Returns false if there is none (or the work limit ran out).
fn insert(
    nodes: &mut Vec<[u32; 2]>,
    full: &mut Vec<bool>,
    node: usize,
    depth: u32,
    len: u32,
    entry: u32,
    budget: &mut i64,
) -> bool {
    *budget -= 1;
    if *budget < 0 {
        return false;
    }
    for bit in 0..2 {
        let child = nodes[node][bit];
        let placed = if depth + 1 == len {
            if child == 0 {
                nodes[node][bit] = LEAF | entry;
                true
            } else {
                false
            }
        } else if child & LEAF != 0 {
            false
        } else {
            let index = if child == 0 {
                nodes.push([0, 0]);
                full.push(false);
                let i = nodes.len() - 1;
                nodes[node][bit] = i as u32;
                i
            } else {
                child as usize
            };
            !full[index] && insert(nodes, full, index, depth + 1, len, entry, budget)
        };
        if placed {
            full[node] = nodes[node].iter().all(|&c| c != 0 && (c & LEAF != 0 || full[c as usize]));
            return true;
        }
    }
    false
}

#[allow(clippy::type_complexity)]
fn build_tree(lengths: &[u8]) -> Result<(Vec<[u32; 2]>, Option<(u32, u32)>), String> {
    let used: Vec<usize> = (0..lengths.len()).filter(|&i| lengths[i] > 0).collect();
    match used.len() {
        0 => return Ok((vec![[0, 0]], None)), // nothing can be decoded from it, and nothing should try
        1 => return Ok((vec![[0, 0]], Some((used[0] as u32, lengths[used[0]] as u32)))),
        _ => {}
    }
    let mut nodes = vec![[0u32; 2]];
    let mut full = vec![false];
    let mut budget = TREE_WORK_LIMIT;
    for &e in &used {
        if !insert(&mut nodes, &mut full, 0, 0, lengths[e] as u32, e as u32, &mut budget) {
            return Err(if budget < 0 {
                "a codebook is too complicated to build".to_string()
            } else {
                "a codebook's code lengths describe an over-full tree".to_string()
            });
        }
    }
    if !full[0] {
        return Err("a codebook's code lengths leave part of the tree unused".to_string());
    }
    Ok((nodes, None))
}

fn parse_codebook(r: &mut Reader, total_floats: &mut usize) -> Result<Codebook, String> {
    if r.read(24) != 0x56_4342 {
        return Err("a codebook does not begin with its marker".to_string());
    }
    let dims = r.read(16) as usize;
    let entries = r.read(24) as usize;
    if dims == 0 || entries == 0 {
        return Err("a codebook has no entries or no dimensions".to_string());
    }
    if entries > MAX_ENTRIES {
        return Err(format!("a codebook has {entries} entries (more than {MAX_ENTRIES} are not handled)"));
    }
    let mut lengths = vec![0u8; entries];
    if r.bit() {
        let mut current = 0usize;
        let mut len = r.read(5) + 1;
        while current < entries {
            let number = r.read(ilog((entries - current) as u32)) as usize;
            if current + number > entries || len > 32 || r.eop {
                return Err("a codebook's ordered code lengths are corrupt".to_string());
            }
            lengths[current..current + number].fill(len as u8);
            current += number;
            len += 1;
        }
    } else {
        let sparse = r.bit();
        for l in lengths.iter_mut() {
            if !sparse || r.bit() {
                *l = (r.read(5) + 1) as u8;
            }
        }
    }
    let lookup = r.read(4);
    let mut vectors = Vec::new();
    match lookup {
        0 => {}
        1 | 2 => {
            let min = float32_unpack(r.read(32));
            let delta = float32_unpack(r.read(32));
            let value_bits = r.read(4) + 1;
            let sequence = r.bit();
            let floats = entries
                .checked_mul(dims)
                .filter(|&n| n <= MAX_BOOK_FLOATS)
                .ok_or("a codebook's vectors are too big")?;
            *total_floats += floats;
            if *total_floats > MAX_TOTAL_BOOK_FLOATS {
                return Err("the codebooks together are too big".to_string());
            }
            let values = if lookup == 1 { lookup1_values(entries, dims) } else { floats };
            let multiplicands: Vec<u32> = (0..values).map(|_| r.read(value_bits)).collect();
            vectors = vec![0.0f32; floats];
            for (e, vector) in vectors.chunks_exact_mut(dims).enumerate() {
                let (mut last, mut divisor) = (0.0f32, 1usize);
                for (i, slot) in vector.iter_mut().enumerate() {
                    let offset = if lookup == 1 { (e / divisor) % values } else { e * dims + i };
                    let v = multiplicands[offset] as f32 * delta + min + last;
                    if sequence {
                        last = v;
                    }
                    *slot = v;
                    divisor = divisor.saturating_mul(values.max(1));
                }
            }
        }
        _ => return Err(format!("a codebook has an unsupported lookup type ({lookup})")),
    }
    if r.eop {
        return Err("the codebooks are cut short".to_string());
    }
    let (nodes, single) = build_tree(&lengths)?;
    Ok(Codebook { dims, nodes, single, vectors })
}

// ------------------------------------------------------------------------------------------------ floor type 1

struct FloorClass {
    dims: usize,
    subclasses: u32,
    masterbook: usize,
    subclass_books: Vec<i32>,
}

struct Floor1 {
    partition_classes: Vec<usize>,
    classes: Vec<FloorClass>,
    multiplier: i32,
    x: Vec<i32>,
    order: Vec<usize>,
    low: Vec<usize>,
    high: Vec<usize>,
}

fn parse_floor1(r: &mut Reader, books: usize) -> Result<Floor1, String> {
    let partitions = r.read(5) as usize;
    let partition_classes: Vec<usize> = (0..partitions).map(|_| r.read(4) as usize).collect();
    let class_count = partition_classes.iter().max().map_or(0, |m| m + 1);
    let mut classes = Vec::with_capacity(class_count);
    for _ in 0..class_count {
        let dims = r.read(3) as usize + 1;
        let subclasses = r.read(2);
        let masterbook = if subclasses != 0 { r.read(8) as usize } else { 0 };
        if subclasses != 0 && masterbook >= books {
            return Err("a floor names a codebook that does not exist".to_string());
        }
        let subclass_books: Vec<i32> = (0..1usize << subclasses).map(|_| r.read(8) as i32 - 1).collect();
        if subclass_books.iter().any(|&b| b >= books as i32) {
            return Err("a floor names a codebook that does not exist".to_string());
        }
        classes.push(FloorClass { dims, subclasses, masterbook, subclass_books });
    }
    let multiplier = r.read(2) as i32 + 1;
    let range_bits = r.read(4);
    let mut x = vec![0i32, 1 << range_bits];
    for &c in &partition_classes {
        for _ in 0..classes[c].dims {
            x.push(r.read(range_bits) as i32);
        }
    }
    if r.eop {
        return Err("the floors are cut short".to_string());
    }
    if x.len() > 65 {
        return Err("a floor has too many points".to_string());
    }
    let mut order: Vec<usize> = (0..x.len()).collect();
    order.sort_by_key(|&i| x[i]);
    if order.windows(2).any(|w| x[w[0]] == x[w[1]]) {
        return Err("a floor has two points at the same position".to_string());
    }
    let (mut low, mut high) = (vec![0usize; x.len()], vec![0usize; x.len()]);
    for i in 2..x.len() {
        let below = (0..i).filter(|&j| x[j] < x[i]).max_by_key(|&j| x[j]);
        let above = (0..i).filter(|&j| x[j] > x[i]).min_by_key(|&j| x[j]);
        low[i] = below.ok_or("a floor's points are not in a usable arrangement")?;
        high[i] = above.ok_or("a floor's points are not in a usable arrangement")?;
    }
    Ok(Floor1 { partition_classes, classes, multiplier, x, order, low, high })
}

/// The integer line the spec draws between two floor points, calling `put(x, y)` for each x from x0 up to x1 - 1.
fn render_line(x0: i32, y0: i32, x1: i32, y1: i32, mut put: impl FnMut(i32, i32)) {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx <= 0 {
        return;
    }
    let base = dy / adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let ady = dy.abs() - base.abs() * adx;
    let (mut x, mut y, mut err) = (x0, y0, 0);
    put(x, y);
    x += 1;
    while x < x1 {
        err += ady;
        if err >= adx {
            err -= adx;
            y += sy;
        } else {
            y += base;
        }
        put(x, y);
        x += 1;
    }
}

fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = x1 - x0;
    let off = dy.abs() * (x - x0) / adx;
    if dy < 0 {
        y0 - off
    } else {
        y0 + off
    }
}

impl Floor1 {
    /// The floor curve for a block of `2 * half` samples, or None if this channel carries no sound in this block.
    fn decode(&self, books: &[Codebook], r: &mut Reader, half: usize, db_table: &[f32; 256]) -> Option<Vec<f32>> {
        if !r.bit() {
            return None;
        }
        let range = [256i32, 128, 86, 64][(self.multiplier - 1) as usize];
        let y_bits = ilog((range - 1) as u32);
        let mut y = vec![0i32; self.x.len()];
        y[0] = r.read(y_bits) as i32;
        y[1] = r.read(y_bits) as i32;
        let mut offset = 2;
        for &ci in &self.partition_classes {
            let class = &self.classes[ci];
            let mask = (1u32 << class.subclasses) - 1;
            let mut cval = if class.subclasses > 0 { books[class.masterbook].decode(r)? as u32 } else { 0 };
            for j in 0..class.dims {
                let book = class.subclass_books[(cval & mask) as usize];
                cval >>= class.subclasses;
                y[offset + j] = if book >= 0 { books[book as usize].decode(r)? as i32 } else { 0 };
            }
            offset += class.dims;
        }
        if r.eop {
            return None;
        }
        // step 1: turn the coded differences into actual heights
        let n = self.x.len();
        let mut final_y = vec![0i32; n];
        let mut used = vec![false; n];
        final_y[0] = y[0];
        final_y[1] = y[1];
        used[0] = true;
        used[1] = true;
        for i in 2..n {
            let (lo, hi) = (self.low[i], self.high[i]);
            let predicted = render_point(self.x[lo], final_y[lo], self.x[hi], final_y[hi], self.x[i]);
            let val = y[i];
            let high_room = range - predicted;
            let low_room = predicted;
            let room = 2 * high_room.min(low_room);
            if val != 0 {
                used[lo] = true;
                used[hi] = true;
                used[i] = true;
                final_y[i] = (if val >= room {
                    if high_room > low_room {
                        val - low_room + predicted
                    } else {
                        predicted - val + high_room - 1
                    }
                } else if val & 1 == 1 {
                    predicted - ((val + 1) >> 1)
                } else {
                    predicted + (val >> 1)
                })
                .clamp(0, range - 1);
            } else {
                final_y[i] = predicted.clamp(0, range - 1);
            }
        }
        // step 2: draw straight lines between the points that are used
        let mut floor = vec![0.0f32; half];
        let mut put = |x: i32, y: i32| {
            if x >= 0 && (x as usize) < half {
                floor[x as usize] = db_table[y.clamp(0, 255) as usize];
            }
        };
        let (mut hx, mut hy) = (0i32, 0i32);
        let (mut lx, mut ly) = (0i32, final_y[self.order[0]] * self.multiplier);
        for &i in &self.order[1..] {
            if used[i] {
                hy = final_y[i] * self.multiplier;
                hx = self.x[i];
                render_line(lx, ly, hx, hy, &mut put);
                lx = hx;
                ly = hy;
            }
        }
        if (hx as usize) < half {
            render_line(hx, hy, half as i32, hy, &mut put);
        }
        Some(floor)
    }
}

// ------------------------------------------------------------------------------------------------ residue

struct Residue {
    kind: u32,
    begin: usize,
    end: usize,
    partition_size: usize,
    classifications: usize,
    classbook: usize,
    books: Vec<[i32; 8]>,
}

fn parse_residue(r: &mut Reader, books: &[Codebook]) -> Result<Residue, String> {
    let kind = r.read(16);
    if kind > 2 {
        return Err(format!("unsupported residue type {kind}"));
    }
    let begin = r.read(24) as usize;
    let end = r.read(24) as usize;
    let partition_size = r.read(24) as usize + 1;
    let classifications = r.read(6) as usize + 1;
    let classbook = r.read(8) as usize;
    if classbook >= books.len() || end < begin {
        return Err("a residue is not valid".to_string());
    }
    let cascade: Vec<u32> = (0..classifications)
        .map(|_| {
            let low = r.read(3);
            let high = if r.bit() { r.read(5) } else { 0 };
            high * 8 + low
        })
        .collect();
    let mut table = Vec::with_capacity(classifications);
    for &c in &cascade {
        let mut row = [-1i32; 8];
        for (bit, slot) in row.iter_mut().enumerate() {
            if c & (1 << bit) != 0 {
                let b = r.read(8) as usize;
                if b >= books.len() || books[b].vectors.is_empty() {
                    return Err("a residue names a codebook that cannot supply vectors".to_string());
                }
                *slot = b as i32;
            }
        }
        table.push(row);
    }
    if r.eop {
        return Err("the residues are cut short".to_string());
    }
    Ok(Residue { kind, begin, end, partition_size, classifications, classbook, books: table })
}

impl Residue {
    /// Decode into `vectors` (one per channel; for type 2 they are interleaved into one first). Anything not decoded
    /// (a channel with no sound, or a packet that ends early) is left as zeros.
    fn decode(&self, books: &[Codebook], r: &mut Reader, vectors: &mut [Vec<f32>], skip: &[bool]) {
        if self.kind == 2 {
            if skip.iter().all(|&s| s) {
                return;
            }
            let (channels, half) = (vectors.len(), vectors[0].len());
            let mut joined = vec![vec![0.0f32; half * channels]];
            self.decode_vectors(books, r, &mut joined, &[false]);
            for (c, v) in vectors.iter_mut().enumerate() {
                for (i, slot) in v.iter_mut().enumerate() {
                    *slot = joined[0][i * channels + c];
                }
            }
        } else {
            self.decode_vectors(books, r, vectors, skip);
        }
    }

    fn decode_vectors(&self, books: &[Codebook], r: &mut Reader, vectors: &mut [Vec<f32>], skip: &[bool]) {
        let size = vectors[0].len();
        let begin = self.begin.min(size);
        let end = self.end.min(size);
        if end <= begin {
            return;
        }
        let classbook = &books[self.classbook];
        let words = classbook.dims;
        let parts = (end - begin) / self.partition_size;
        let channels = vectors.len();
        let mut classes = vec![vec![0usize; parts + words]; channels];
        for pass in 0..8 {
            let mut p = 0;
            while p < parts {
                if pass == 0 {
                    for j in 0..channels {
                        if skip[j] {
                            continue;
                        }
                        let Some(mut temp) = classbook.decode(r) else { return };
                        for i in (0..words).rev() {
                            classes[j][p + i] = temp % self.classifications;
                            temp /= self.classifications;
                        }
                    }
                }
                for _ in 0..words {
                    if p >= parts {
                        break;
                    }
                    for j in 0..channels {
                        if skip[j] {
                            continue;
                        }
                        let book_index = self.books[classes[j][p]][pass];
                        if book_index < 0 {
                            continue;
                        }
                        let book = &books[book_index as usize];
                        let offset = begin + p * self.partition_size;
                        if !self.decode_partition(book, r, &mut vectors[j], offset) {
                            return;
                        }
                    }
                    p += 1;
                }
            }
        }
    }

    /// Add one partition's vectors into `v`. False if the packet ran out.
    fn decode_partition(&self, book: &Codebook, r: &mut Reader, v: &mut [f32], offset: usize) -> bool {
        let dims = book.dims;
        if self.kind == 0 {
            let step = self.partition_size / dims;
            for i in 0..step {
                let Some(entry) = book.decode(r) else { return false };
                let Some(vec) = book.vector(entry) else { return false };
                for (j, &value) in vec.iter().enumerate() {
                    if let Some(slot) = v.get_mut(offset + i + j * step) {
                        *slot += value;
                    }
                }
            }
        } else {
            let mut i = 0;
            while i < self.partition_size {
                let Some(entry) = book.decode(r) else { return false };
                let Some(vec) = book.vector(entry) else { return false };
                for (j, &value) in vec.iter().enumerate() {
                    if let Some(slot) = v.get_mut(offset + i + j) {
                        *slot += value;
                    }
                }
                i += dims;
            }
        }
        true
    }
}

// ------------------------------------------------------------------------------------------------ setup

struct Mapping {
    /// (floor, residue) for each submap
    submaps: Vec<(usize, usize)>,
    /// (magnitude channel, angle channel) for each coupling step
    coupling: Vec<(usize, usize)>,
    /// which submap each channel uses
    mux: Vec<usize>,
}

struct Mode {
    long: bool,
    mapping: usize,
}

struct Setup {
    codebooks: Vec<Codebook>,
    floors: Vec<Floor1>,
    residues: Vec<Residue>,
    mappings: Vec<Mapping>,
    modes: Vec<Mode>,
}

struct Ident {
    channels: usize,
    sample_rate: u32,
    blocksize: [usize; 2],
}

fn parse_ident(data: &[u8]) -> Result<Ident, String> {
    if data.len() < 30 || data[0] != 1 || &data[1..7] != b"vorbis" {
        return Err("the Vorbis identification header is not valid".to_string());
    }
    let mut r = Reader::new(&data[7..]);
    if r.read(32) != 0 {
        return Err("this Vorbis version is not supported".to_string());
    }
    let channels = r.read(8) as usize;
    let sample_rate = r.read(32);
    for _ in 0..3 {
        r.read(32); // the bit rates
    }
    let (b0, b1) = (r.read(4), r.read(4));
    if !r.bit() || r.eop {
        return Err("the Vorbis identification header is not valid".to_string());
    }
    if channels == 0 || channels > BK_AUDIO_MAX_CHANNELS as usize {
        return Err(format!("the Vorbis stream has {channels} channels (1 to {BK_AUDIO_MAX_CHANNELS} are handled)"));
    }
    if !(BK_AUDIO_MIN_SAMPLE_RATE..=BK_AUDIO_MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(format!("the Vorbis stream has an unusable sample rate ({sample_rate} Hz)"));
    }
    if !(6..=13).contains(&b0) || !(6..=13).contains(&b1) || b0 > b1 {
        return Err("the Vorbis block sizes are not valid".to_string());
    }
    Ok(Ident { channels, sample_rate, blocksize: [1 << b0, 1 << b1] })
}

fn parse_setup(data: &[u8], channels: usize) -> Result<Setup, String> {
    if data.len() < 8 || data[0] != 5 || &data[1..7] != b"vorbis" {
        return Err("the Vorbis setup header is not valid".to_string());
    }
    let mut r = Reader::new(&data[7..]);
    let mut total_floats = 0;
    let codebooks: Vec<Codebook> =
        (0..r.read(8) as usize + 1).map(|_| parse_codebook(&mut r, &mut total_floats)).collect::<Result<_, _>>()?;
    for _ in 0..r.read(6) + 1 {
        if r.read(16) != 0 {
            return Err("the Vorbis stream uses a time-domain transform that does not exist".to_string());
        }
    }
    let mut floors = Vec::new();
    for _ in 0..r.read(6) + 1 {
        match r.read(16) {
            1 => floors.push(parse_floor1(&mut r, codebooks.len())?),
            0 => return Err("floor type 0 (the old LSP floor) is not supported".to_string()),
            t => return Err(format!("unknown floor type {t}")),
        }
    }
    let mut residues = Vec::new();
    for _ in 0..r.read(6) + 1 {
        residues.push(parse_residue(&mut r, &codebooks)?);
    }
    let mut mappings = Vec::new();
    for _ in 0..r.read(6) + 1 {
        if r.read(16) != 0 {
            return Err("the Vorbis stream uses a channel mapping type that does not exist".to_string());
        }
        let submaps = if r.bit() { r.read(4) as usize + 1 } else { 1 };
        let mut coupling = Vec::new();
        if r.bit() {
            let bits = ilog(channels as u32 - 1);
            for _ in 0..r.read(8) + 1 {
                let (m, a) = (r.read(bits) as usize, r.read(bits) as usize);
                if m == a || m >= channels || a >= channels {
                    return Err("a channel coupling step names channels that do not exist".to_string());
                }
                coupling.push((m, a));
            }
        }
        if r.read(2) != 0 {
            return Err("a channel mapping has reserved bits set".to_string());
        }
        let mux: Vec<usize> =
            if submaps > 1 { (0..channels).map(|_| r.read(4) as usize).collect() } else { vec![0; channels] };
        if mux.iter().any(|&m| m >= submaps) {
            return Err("a channel is assigned to a submap that does not exist".to_string());
        }
        let mut subs = Vec::new();
        for _ in 0..submaps {
            r.read(8); // a time-domain configuration number, unused
            let (f, res) = (r.read(8) as usize, r.read(8) as usize);
            if f >= floors.len() || res >= residues.len() {
                return Err("a submap names a floor or residue that does not exist".to_string());
            }
            subs.push((f, res));
        }
        mappings.push(Mapping { submaps: subs, coupling, mux });
    }
    let mut modes = Vec::new();
    for _ in 0..r.read(6) + 1 {
        let long = r.bit();
        let (window, transform, mapping) = (r.read(16), r.read(16), r.read(8) as usize);
        if window != 0 || transform != 0 || mapping >= mappings.len() {
            return Err("a Vorbis mode is not valid".to_string());
        }
        modes.push(Mode { long, mapping });
    }
    if !r.bit() || r.eop {
        return Err("the Vorbis setup header is cut short or damaged".to_string());
    }
    Ok(Setup { codebooks, floors, residues, mappings, modes })
}

// ------------------------------------------------------------------------------------------------ transform

/// The inverse MDCT of one block size, done as a DCT-IV through a quarter-size complex FFT.
struct Imdct {
    n: usize,
    pre: Vec<(f32, f32)>,
    post: Vec<(f32, f32)>,
    rev: Vec<usize>,
    twiddle: Vec<(f32, f32)>,
}

impl Imdct {
    fn new(n: usize) -> Self {
        let m = n / 2;
        let size = m / 2;
        let pre = (0..size)
            .map(|j| (-PI * (j as f64 + 0.25) / m as f64).sin_cos())
            .map(|(s, c)| (c as f32, s as f32))
            .collect();
        let post =
            (0..size).map(|j| (-PI * j as f64 / m as f64).sin_cos()).map(|(s, c)| (c as f32, s as f32)).collect();
        let bits = size.trailing_zeros();
        let rev = (0..size).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();
        let twiddle = (0..size / 2)
            .map(|k| (-2.0 * PI * k as f64 / size as f64).sin_cos())
            .map(|(s, c)| (c as f32, s as f32))
            .collect();
        Imdct { n, pre, post, rev, twiddle }
    }

    fn fft(&self, re: &mut [f32], im: &mut [f32]) {
        let size = re.len();
        for (i, &j) in self.rev.iter().enumerate().take(size) {
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= size {
            let stride = size / len;
            for start in (0..size).step_by(len) {
                for k in 0..len / 2 {
                    let (cr, ci) = self.twiddle[k * stride];
                    let (a, b) = (start + k, start + k + len / 2);
                    let tr = re[b] * cr - im[b] * ci;
                    let ti = re[b] * ci + im[b] * cr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
    }

    /// `spectrum` has n / 2 values; `out` gets n.
    fn transform(&self, spectrum: &[f32], out: &mut [f32]) {
        let m = self.n / 2;
        let size = m / 2;
        let mut re = vec![0.0f32; size];
        let mut im = vec![0.0f32; size];
        for j in 0..size {
            let (a, b) = (spectrum[2 * j], spectrum[m - 1 - 2 * j]);
            let (pr, pi) = self.pre[j];
            re[j] = a * pr - b * pi;
            im[j] = a * pi + b * pr;
        }
        self.fft(&mut re, &mut im);
        let mut u = vec![0.0f32; m];
        for k in 0..size {
            let (pr, pi) = self.post[k];
            u[2 * k] = re[k] * pr - im[k] * pi;
            u[m - 1 - 2 * k] = -(re[k] * pi + im[k] * pr);
        }
        let h = m / 2;
        for (i, slot) in out.iter_mut().enumerate().take(self.n) {
            *slot = if i < h {
                u[i + h]
            } else if i < 3 * h {
                -u[3 * h - 1 - i]
            } else {
                -u[i - 3 * h]
            };
        }
    }
}

/// The rising half of Vorbis's window: sin(pi/2 * sin^2(...)). The falling half is this one backwards.
fn window_slope(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let s = (PI / 2.0 * (i as f64 + 0.5) / len as f64).sin();
            (PI / 2.0 * s * s).sin() as f32
        })
        .collect()
}

/// Standard WAV channel order from Vorbis's: for each channel count, which Vorbis channel goes in each output slot.
fn wav_order(channels: usize) -> &'static [usize] {
    match channels {
        3 => &[0, 2, 1],
        5 => &[0, 2, 1, 3, 4],
        6 => &[0, 2, 1, 5, 3, 4],
        7 => &[0, 2, 1, 6, 5, 3, 4],
        8 => &[0, 2, 1, 7, 5, 6, 3, 4],
        _ => &[0, 1, 2, 3], // 1, 2 and 4 channels are the same in both
    }
}

fn db_table() -> [f32; 256] {
    let mut t = [0.0f32; 256];
    for (i, slot) in t.iter_mut().enumerate() {
        *slot = 10f64.powf((i as f64 - 255.0) * 7.0 / 256.0) as f32;
    }
    t
}

struct Decoder {
    ident: Ident,
    setup: Setup,
    imdct: [Imdct; 2],
    slopes: [Vec<f32>; 2],
    table: [f32; 256],
    prev_n: usize,
    tail: Vec<Vec<f32>>,
}

fn two_mut(v: &mut [Vec<f32>], i: usize, j: usize) -> (&mut Vec<f32>, &mut Vec<f32>) {
    if i < j {
        let (a, b) = v.split_at_mut(j);
        (&mut a[i], &mut b[0])
    } else {
        let (a, b) = v.split_at_mut(i);
        (&mut b[0], &mut a[j])
    }
}

impl Decoder {
    fn new(ident: Ident, setup: Setup) -> Self {
        let [b0, b1] = ident.blocksize;
        let channels = ident.channels;
        Decoder {
            imdct: [Imdct::new(b0), Imdct::new(b1)],
            slopes: [window_slope(b0 / 2), window_slope(b1 / 2)],
            table: db_table(),
            prev_n: 0,
            tail: vec![Vec::new(); channels],
            ident,
            setup,
        }
    }

    /// Forgets the previous block (to start again somewhere else).
    fn reset(&mut self) {
        self.prev_n = 0;
        for t in &mut self.tail {
            t.clear();
        }
    }

    /// Multiply a block's `n` samples by its window.
    fn apply_window(&self, y: &mut [f32], long: bool, prev_long: bool, next_long: bool) {
        let n = y.len();
        let half = n / 2;
        let (short_slope, long_slope) = (&self.slopes[0], &self.slopes[1]);
        let b0 = self.ident.blocksize[0];
        // left half
        let (left_start, left_slope) = if !long {
            (0, short_slope)
        } else if prev_long {
            (0, long_slope)
        } else {
            (n / 4 - b0 / 4, short_slope)
        };
        for v in &mut y[..left_start] {
            *v = 0.0;
        }
        for (v, w) in y[left_start..half].iter_mut().zip(left_slope.iter().chain(std::iter::repeat(&1.0))) {
            *v *= w;
        }
        // right half
        let (right_start, right_slope) = if !long {
            (half, short_slope)
        } else if next_long {
            (half, long_slope)
        } else {
            (3 * n / 4 - b0 / 4, short_slope)
        };
        let slope_end = (right_start + right_slope.len()).min(n);
        for (v, w) in y[right_start..slope_end].iter_mut().zip(right_slope.iter().rev()) {
            *v *= w;
        }
        for v in &mut y[slope_end..] {
            *v = 0.0;
        }
    }

    /// Decode one audio packet, appending finished samples to `out` (one vector per channel). Returns how many frames.
    fn decode_packet(&mut self, packet: &[u8], out: &mut [Vec<f32>]) -> Result<usize, String> {
        let mut r = Reader::new(packet);
        if r.bit() {
            return Err("an audio packet is expected here".to_string());
        }
        let setup = &self.setup;
        let mode = setup
            .modes
            .get(r.read(ilog(setup.modes.len() as u32 - 1)) as usize)
            .ok_or("a packet names a mode that does not exist")?;
        let long = mode.long;
        let n = self.ident.blocksize[long as usize];
        let half = n / 2;
        let (prev_long, next_long) = if long { (r.bit(), r.bit()) } else { (false, false) };
        let mapping = &setup.mappings[mode.mapping];
        let channels = self.ident.channels;

        let floors: Vec<Option<Vec<f32>>> = (0..channels)
            .map(|c| {
                setup.floors[mapping.submaps[mapping.mux[c]].0].decode(&setup.codebooks, &mut r, half, &self.table)
            })
            .collect();
        let mut no_residue: Vec<bool> = floors.iter().map(|f| f.is_none()).collect();
        for &(m, a) in &mapping.coupling {
            if !no_residue[m] || !no_residue[a] {
                no_residue[m] = false;
                no_residue[a] = false;
            }
        }
        let mut residue = vec![vec![0.0f32; half]; channels];
        for (s, &(_, residue_index)) in mapping.submaps.iter().enumerate() {
            let members: Vec<usize> = (0..channels).filter(|&c| mapping.mux[c] == s).collect();
            if members.is_empty() {
                continue;
            }
            let skip: Vec<bool> = members.iter().map(|&c| no_residue[c]).collect();
            let mut vectors: Vec<Vec<f32>> = members.iter().map(|&c| std::mem::take(&mut residue[c])).collect();
            setup.residues[residue_index].decode(&setup.codebooks, &mut r, &mut vectors, &skip);
            for (&c, v) in members.iter().zip(vectors) {
                residue[c] = v;
            }
        }
        // undo the channel coupling (square polar), last step first
        for &(m, a) in mapping.coupling.iter().rev() {
            let (mag, ang) = two_mut(&mut residue, m, a);
            for (mv, av) in mag.iter_mut().zip(ang.iter_mut()) {
                let (magnitude, angle) = (*mv, *av);
                let (new_m, new_a) = if magnitude > 0.0 {
                    if angle > 0.0 {
                        (magnitude, magnitude - angle)
                    } else {
                        (magnitude + angle, magnitude)
                    }
                } else if angle > 0.0 {
                    (magnitude, magnitude + angle)
                } else {
                    (magnitude - angle, magnitude)
                };
                *mv = new_m;
                *av = new_a;
            }
        }
        // spectrum = floor x residue, then back to the time domain
        let mut blocks: Vec<Vec<f32>> = Vec::with_capacity(channels);
        for (c, floor) in floors.iter().enumerate() {
            let mut y = vec![0.0f32; n];
            if let Some(f) = floor {
                let spectrum: Vec<f32> = residue[c].iter().zip(f).map(|(a, b)| a * b).collect();
                self.imdct[long as usize].transform(&spectrum, &mut y);
                self.apply_window(&mut y, long, prev_long, next_long);
            }
            blocks.push(y);
        }
        // overlap with the previous block: the output runs from the previous block's centre to this one's
        let frames = if self.prev_n == 0 { 0 } else { self.prev_n / 4 + n / 4 };
        let shift = self.prev_n as isize / 4 - n as isize / 4;
        for (c, y) in blocks.iter().enumerate() {
            if self.prev_n != 0 {
                for t in 0..frames {
                    let mut v = self.tail[c].get(t).copied().unwrap_or(0.0);
                    let j = t as isize - shift;
                    if j >= 0 && (j as usize) < n {
                        v += y[j as usize];
                    }
                    out[c].push(v);
                }
            }
            self.tail[c] = y[half..].to_vec();
        }
        self.prev_n = n;
        Ok(frames)
    }
}

/// Decode an Ogg Vorbis file.
pub fn decode_ogg_vorbis(data: &[u8]) -> Result<AudioBuffer, super::AudioError> {
    decode_ogg_vorbis_text(data).map_err(super::AudioError::decode)
}

pub(crate) fn decode_ogg_vorbis_text(data: &[u8]) -> Result<AudioBuffer, String> {
    let stream = ogg::read_stream(data).map_err(|e| e.message)?;
    let packets = &stream.packets;
    let first = packets.first().ok_or("the Ogg stream holds no packets")?;
    if !first.data.starts_with(b"\x01vorbis") {
        return Err(if first.data.starts_with(b"OpusHead") {
            "Ogg Opus files are not supported yet".to_string()
        } else if first.data.starts_with(b"\x7fFLAC") {
            "Ogg FLAC files are not supported".to_string()
        } else if first.data.starts_with(b"Speex") {
            "Ogg Speex files are not supported".to_string()
        } else {
            "this Ogg stream is not Vorbis audio".to_string()
        });
    }
    if packets.len() < 3 {
        return Err("the Vorbis stream ends before its headers do".to_string());
    }
    let ident = parse_ident(&first.data)?;
    if !packets[1].data.starts_with(b"\x03vorbis") {
        return Err("the Vorbis comment header is missing".to_string());
    }
    let setup = parse_setup(&packets[2].data, ident.channels)?;
    let (channels, rate) = (ident.channels, ident.sample_rate);
    let mut decoder = Decoder::new(ident, setup);
    let mut out: Vec<Vec<f32>> = vec![Vec::new(); channels];
    let mut produced = 0usize;
    // Where the audio ends. A page's position is the number of samples up to the end of its last packet, so the last
    // page tells us how much padding the final block added at the END, and that is cut off. The start is never
    // trimmed: a short file's one page is also its last, and what it declares less than was produced is that end
    // padding. Streams cut from a longer recording carry absolute positions (the first page's is far above what has
    // been produced); those are shifted back so the audio starts at zero.
    let packet_count = packets.len() - 3;
    let (mut offset, mut have_first, mut last_granule) = (0usize, false, None);
    for (index, packet) in packets[3..].iter().enumerate() {
        super::cancel::check()?;
        if packet.data.is_empty() || packet.data[0] & 1 != 0 {
            continue;
        }
        match decoder.decode_packet(&packet.data, &mut out) {
            Ok(frames) => produced += frames,
            Err(e) if produced == 0 => return Err(e),
            Err(_) => break,
        }
        if produced * channels > BK_AUDIO_MAX_SAMPLES {
            return Err("that is too much audio".to_string());
        }
        if let Some(g) = packet.granule.filter(|&g| g >= 0) {
            if !have_first {
                have_first = true;
                if index + 1 != packet_count {
                    offset = (g as usize).saturating_sub(produced);
                }
            }
            last_granule = Some(g as usize);
        }
    }
    let end = last_granule.map_or(produced, |g| g.saturating_sub(offset).min(produced));
    if end == 0 {
        return Err("the Vorbis stream holds no audio".to_string());
    }
    let order = wav_order(channels);
    // the output columns in standard order, then interleaved frame by frame
    let columns: Vec<&[f32]> = (0..channels)
        .map(|slot| &out[order.get(slot).copied().filter(|&c| c < channels).unwrap_or(slot)][..end])
        .collect();
    let mut interleaved = Vec::with_capacity(end * channels);
    for i in 0..end {
        interleaved.extend(columns.iter().map(|column| column[i]));
    }
    AudioBuffer::from_samples(rate, channels as u16, interleaved).map_err(|e| e.message)
}

/// The error for an Ogg stream whose first packet is not Vorbis.
fn not_vorbis(first: &[u8]) -> String {
    if first.starts_with(b"OpusHead") {
        "Ogg Opus files are not supported yet".to_string()
    } else if first.starts_with(b"\x7fFLAC") {
        "Ogg FLAC files are not supported".to_string()
    } else if first.starts_with(b"Speex") {
        "Ogg Speex files are not supported".to_string()
    } else {
        "this Ogg stream is not Vorbis audio".to_string()
    }
}

/// Reads an Ogg Vorbis stream a packet at a time, from a file or from memory, giving exactly what
/// [`decode_ogg_vorbis`] gives.
pub(crate) struct VorbisStream<S: Source> {
    reader: ogg::PacketReader<S>,
    decoder: Decoder,
    channels: usize,
    rate: u32,
    /// Where the audio pages begin (after the headers).
    audio_start: u64,
    /// Frames produced so far (in the decoder's count), and the offset from that to the page positions.
    produced: u64,
    offset: u64,
    have_first: bool,
    last_granule: Option<u64>,
    /// Decoded frames not given out yet, one vector per channel (Vorbis order), starting at frame `pending_at`.
    pending: Vec<Vec<f32>>,
    pending_at: u64,
    /// Reading has come to its end; what ended it, if it was damage.
    ended: bool,
    error: Option<String>,
    /// After a seek, frames are decoded before the position they belong at is known (`produced` is unknown until a
    /// packet carrying a page position has been decoded).
    placing: bool,
    /// The stream's last page position, read from the end of the file (for the length).
    final_granule: Option<u64>,
    /// A seek has moved away from the start.
    seeked: bool,
}

impl<S: Source> VorbisStream<S> {
    pub fn open(mut win: Window<S>) -> Result<Self, String> {
        let head = win.get(0, 4)?.to_vec();
        if !ogg::is_ogg(&head) {
            return Err("not an Ogg file".to_string());
        }
        let mut reader = ogg::PacketReader::new(win, 0);
        let first = reader.next_packet()?.ok_or("the Ogg stream holds no packets")?;
        if !first.data.starts_with(b"\x01vorbis") {
            return Err(not_vorbis(&first.data));
        }
        let comment = reader.next_packet()?;
        let setup = reader.next_packet()?;
        let (Some(comment), Some(setup)) = (comment, setup) else {
            return Err("the Vorbis stream ends before its headers do".to_string());
        };
        let ident = parse_ident(&first.data)?;
        if !comment.data.starts_with(b"\x03vorbis") {
            return Err("the Vorbis comment header is missing".to_string());
        }
        let setup = parse_setup(&setup.data, ident.channels)?;
        let (channels, rate) = (ident.channels, ident.sample_rate);
        let audio_start = reader.position();
        let mut s = VorbisStream {
            reader,
            decoder: Decoder::new(ident, setup),
            channels,
            rate,
            audio_start,
            produced: 0,
            offset: 0,
            have_first: false,
            last_granule: None,
            pending: vec![Vec::new(); channels],
            pending_at: 0,
            ended: false,
            error: None,
            placing: false,
            final_granule: None,
            seeked: false,
        };
        s.final_granule = s.last_page_granule()?;
        // decode up to the first page position, so the offset (and so the length) is known; what is decoded is kept
        while !s.have_first && !s.ended {
            s.step()?;
        }
        Ok(s)
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The length, from the last page's position (if the stream gives positions).
    pub fn total(&self) -> Option<u64> {
        if !self.have_first {
            return None;
        }
        self.final_granule.map(|g| g.saturating_sub(self.offset))
    }

    /// The position of the last page of this stream that has one (looking at the end of the file only).
    fn last_page_granule(&mut self) -> Result<Option<u64>, String> {
        let Some(serial) = self.reader.serial else { return Ok(None) };
        let len = self.reader.win.len();
        let from = len.saturating_sub(2 * ogg::MAX_PAGE as u64).max(self.audio_start);
        let tail = self.reader.win.get(from, (len - from) as usize)?.to_vec();
        let mut best = None;
        let mut i = 0;
        while i + 27 <= tail.len() {
            if &tail[i..i + 4] == b"OggS" {
                if let Some(p) = ogg::parse_page(&tail[i..], from + i as u64) {
                    if p.serial == serial && p.granule >= 0 {
                        best = Some(p.granule as u64);
                    }
                    i += (p.end - p.offset) as usize;
                    continue;
                }
            }
            i += 1;
        }
        Ok(best)
    }

    /// Decodes one more audio packet (or reaches the end). Errors are kept for after the audio before them.
    fn step(&mut self) -> Result<(), String> {
        let packet = match self.reader.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => {
                self.ended = true;
                if self.reader.damaged {
                    self.error = Some("the Ogg data is damaged or cut short".to_string());
                }
                return Ok(());
            }
            Err(e) => {
                self.ended = true;
                self.error = Some(e);
                return Ok(());
            }
        };
        if packet.data.is_empty() || packet.data[0] & 1 != 0 {
            return Ok(());
        }
        let before = self.pending[0].len();
        match self.decoder.decode_packet(&packet.data, &mut self.pending) {
            Ok(frames) => {
                if !self.placing {
                    self.produced += frames as u64;
                }
            }
            Err(e) => {
                for p in &mut self.pending {
                    p.truncate(before);
                }
                self.ended = true;
                self.error = Some(e);
                return Ok(());
            }
        }
        if let Some(g) = packet.granule.filter(|&g| g >= 0) {
            let g = g as u64;
            if self.placing {
                // now the frames decoded since the seek can be placed: they end at this page position
                self.placing = false;
                self.produced = g.saturating_sub(self.offset);
                self.pending_at = self.produced.saturating_sub(self.pending[0].len() as u64);
            } else if !self.have_first {
                self.have_first = true;
                if self.reader.has_more()? {
                    self.offset = g.saturating_sub(self.produced);
                }
            }
            self.last_granule = Some(g);
        }
        Ok(())
    }

    /// Where the audio ends, as far as is known: what the last page position says, and never more than was produced.
    fn end_limit(&self) -> Option<u64> {
        match self.last_granule {
            Some(g) => Some(g.saturating_sub(self.offset).min(self.produced)),
            None if self.ended => Some(self.produced),
            None => None,
        }
    }

    /// Appends the next frames to `out` (interleaved, in WAV channel order). Ok(false) at the end; an error comes after
    /// the audio before it.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        loop {
            if !self.placing {
                if let Some(limit) = self.end_limit() {
                    let held = self.pending[0].len() as u64;
                    let to = limit.min(self.pending_at + held);
                    if to > self.pending_at {
                        let n = (to - self.pending_at) as usize;
                        let order = wav_order(self.channels);
                        let cols: Vec<usize> = (0..self.channels)
                            .map(|slot| order.get(slot).copied().filter(|&c| c < self.channels).unwrap_or(slot))
                            .collect();
                        out.reserve(n * self.channels);
                        let pending = &self.pending;
                        out.extend((0..n).flat_map(|i| cols.iter().map(move |&c| pending[c][i])));
                        for p in &mut self.pending {
                            p.drain(..n);
                        }
                        self.pending_at = to;
                        return Ok(true);
                    }
                }
            }
            if self.ended {
                if let Some(e) = self.error.take() {
                    return Err(e);
                }
                if !self.placing && self.pending_at == 0 && !self.seeked {
                    return Err("the Vorbis stream holds no audio".to_string());
                }
                return Ok(false);
            }
            self.step()?;
        }
    }

    /// The last page (of this stream, with a position) whose position is below `granule`, searching by halves.
    fn page_before(&mut self, granule: u64) -> Result<Option<ogg::PageInfo>, String> {
        let serial = self.reader.serial.unwrap_or(0);
        let len = self.reader.win.len();
        let (mut lo, mut hi) = (self.audio_start, len);
        let mut best = None;
        while hi - lo > 1 << 16 {
            let mid = lo + (hi - lo) / 2;
            match self.page_with_position(mid, hi, serial)? {
                Some(p) if (p.granule as u64) < granule => {
                    best = Some(p);
                    lo = p.end;
                }
                _ => hi = mid,
            }
        }
        let mut at = lo;
        while let Some(p) = self.page_with_position(at, len, serial)? {
            if (p.granule as u64) >= granule {
                break;
            }
            best = Some(p);
            at = p.end;
        }
        Ok(best)
    }

    /// The first page of the stream, with a position, starting at or after `from` (and before `limit`).
    fn page_with_position(&mut self, from: u64, limit: u64, serial: u32) -> Result<Option<ogg::PageInfo>, String> {
        let mut at = from;
        while at + 27 <= limit {
            let d = self.reader.win.get(at, ogg::MAX_PAGE)?;
            if d.len() < 27 {
                return Ok(None);
            }
            match d.windows(4).position(|w| w == b"OggS") {
                Some(i) if i > 0 => at += i as u64,
                Some(_) => match ogg::parse_page(d, at) {
                    Some(p) if p.serial == serial && p.granule >= 0 => return Ok(Some(p)),
                    Some(p) => at = p.end,
                    None => at += 1,
                },
                None => at += (d.len() - 3) as u64,
            }
        }
        Ok(None)
    }

    /// Starts again from the first audio packet.
    fn rewind(&mut self) {
        self.reader.restart_at(self.audio_start);
        self.decoder.reset();
        for p in &mut self.pending {
            p.clear();
        }
        self.produced = 0;
        self.pending_at = 0;
        self.ended = false;
        self.error = None;
        self.placing = false;
        self.last_granule = None;
        self.have_first = false;
        self.offset = 0;
    }

    /// Goes to frame `target` (or to the end). Returns the frame it really went to, at or before `target` (the caller
    /// skips the rest).
    pub fn seek(&mut self, target: u64) -> Result<u64, String> {
        self.seeked = target > 0;
        if !self.have_first {
            self.rewind();
            self.seeked = target > 0;
            return Ok(0);
        }
        let g = target + self.offset;
        let p = self.page_before(g)?;
        let q = match p {
            Some(p) => self.page_before(p.granule as u64)?,
            None => None,
        };
        let Some(q) = q else {
            self.rewind();
            self.seeked = target > 0;
            return Ok(0);
        };
        // read from page `q`: its first whole packet only sets up the overlap, and the first page position after it
        // says where the frames are
        let (offset, last) = (self.offset, self.last_granule);
        self.reader.restart_at(q.offset);
        self.decoder.reset();
        for p in &mut self.pending {
            p.clear();
        }
        self.ended = false;
        self.error = None;
        self.placing = true;
        self.offset = offset;
        self.last_granule = last;
        while self.placing && !self.ended {
            self.step()?;
        }
        if self.placing {
            // no page position after the seek point: the stream ends there
            self.placing = false;
            for p in &mut self.pending {
                p.clear();
            }
            self.produced = self.pending_at;
            return Ok(self.pending_at.min(target));
        }
        if self.pending_at > target {
            // the frames could not be placed early enough (an unusual file): read from the start instead
            self.rewind();
            self.seeked = target > 0;
            return Ok(0);
        }
        Ok(self.pending_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    #[test]
    fn bits_are_read_least_significant_first_and_past_the_end_is_noticed() {
        let mut r = Reader::new(&[0b1010_1100, 0b0000_0011]);
        assert_eq!(r.read(3), 0b100);
        assert_eq!(r.read(5), 0b10101);
        assert_eq!(r.read(4), 0b0011);
        assert!(!r.eop);
        assert_eq!(r.read(8), 0, "what is not there reads as zeros");
        assert!(r.eop);
        assert_eq!(Reader::new(&[0xFF, 0xFF, 0xFF, 0xFF]).read(32), u32::MAX);
    }

    #[test]
    fn small_helpers_match_the_spec() {
        assert_eq!([0, 1, 2, 3, 4, 7, 8, 255, 256].map(ilog), [0, 1, 2, 2, 3, 3, 4, 8, 9]);
        assert_eq!(float32_unpack((788 << 21) | 1), 1.0);
        assert_eq!(float32_unpack(0x8000_0000 | (788 << 21) | 1), -1.0);
        assert_eq!(float32_unpack((789 << 21) | 3), 6.0);
        assert_eq!(lookup1_values(1000, 3), 10);
        assert_eq!(lookup1_values(999, 3), 9);
        assert_eq!(lookup1_values(1024, 10), 2);
        assert_eq!(lookup1_values(5, 1), 5);
        assert_eq!(lookup1_values(1, 4), 1);
        let t = db_table();
        assert_eq!(t[255], 1.0);
        assert!((t[252] - 0.827_882_6).abs() < 1e-6 && (t[0] - 1.0649863e-7).abs() < 1e-12, "{} {}", t[252], t[0]);
    }

    /// Read `bits` from a bit string such as "0100" (first bit first) through the codebook.
    fn decode_bits(book: &Codebook, bits: &str) -> Option<usize> {
        let mut bytes = vec![0u8; bits.len() / 8 + 1];
        for (i, c) in bits.chars().enumerate() {
            if c == '1' {
                bytes[i / 8] |= 1 << (i % 8);
            }
        }
        book.decode(&mut Reader::new(&bytes))
    }

    #[test]
    fn codewords_are_assigned_the_way_the_spec_says() {
        // the example in the specification: lengths 2, 4, 4, 4, 4, 2, 3, 3 give 00 0100 0101 0110 0111 10 110 111
        let (nodes, single) = build_tree(&[2, 4, 4, 4, 4, 2, 3, 3]).unwrap();
        assert!(single.is_none());
        let book = Codebook { dims: 1, nodes, single, vectors: vec![] };
        for (entry, code) in ["00", "0100", "0101", "0110", "0111", "10", "110", "111"].iter().enumerate() {
            assert_eq!(decode_bits(&book, code), Some(entry), "code {code}");
        }
    }

    #[test]
    fn code_lengths_that_do_not_form_a_proper_tree_are_refused() {
        assert!(build_tree(&[1, 1, 1]).unwrap_err().contains("over-full"));
        assert!(build_tree(&[2, 2, 2]).unwrap_err().contains("unused"));
        assert!(build_tree(&[1, 2]).unwrap_err().contains("unused"));
        let (_, single) = build_tree(&[0, 0, 3, 0]).unwrap();
        assert_eq!(single, Some((2, 3)), "a single used entry is the one allowed incomplete tree");
        assert!(build_tree(&[0, 0]).unwrap().1.is_none(), "no used entries");
    }

    #[test]
    fn the_integer_line_is_the_one_in_the_spec() {
        let mut points = Vec::new();
        render_line(0, 0, 4, 10, |x, y| points.push((x, y)));
        assert_eq!(points, vec![(0, 0), (1, 2), (2, 5), (3, 7)]);
        let mut down = Vec::new();
        render_line(2, 20, 6, 8, |x, y| down.push((x, y)));
        assert_eq!(down, vec![(2, 20), (3, 17), (4, 14), (5, 11)], "falling lines step the same way");
        let mut none = Vec::new();
        render_line(5, 1, 5, 9, |x, y| none.push((x, y)));
        assert!(none.is_empty(), "an empty span draws nothing");
        assert_eq!(render_point(0, 0, 10, 20, 5), 10);
        assert_eq!(render_point(0, 30, 10, 0, 5), 15);
    }

    #[test]
    fn the_fast_inverse_mdct_equals_the_direct_formula() {
        for n in [64usize, 128, 256, 1024, 2048] {
            let spectrum: Vec<f32> =
                (0..n / 2).map(|i| ((i * 7 % 13) as f32 - 6.0) / 6.0 + (i as f32 * 0.01).sin()).collect();
            let mut fast = vec![0.0f32; n];
            Imdct::new(n).transform(&spectrum, &mut fast);
            let mut worst = 0.0f64;
            for (i, &got) in fast.iter().enumerate() {
                let want: f64 = spectrum
                    .iter()
                    .enumerate()
                    .map(|(k, &x)| {
                        x as f64 * (2.0 * PI / n as f64 * (i as f64 + 0.5 + n as f64 / 4.0) * (k as f64 + 0.5)).cos()
                    })
                    .sum();
                worst = worst.max((got as f64 - want).abs());
            }
            assert!(worst < 1e-3, "n = {n}: differs from the direct formula by {worst}");
        }
    }

    #[test]
    fn the_window_halves_add_up_to_exactly_one_in_power() {
        for len in [32usize, 64, 1024] {
            let s = window_slope(len);
            for i in 0..len {
                let (a, b) = (s[i], s[len - 1 - i]);
                assert!((a * a + b * b - 1.0).abs() < 1e-6, "len {len}, i {i}");
            }
            assert!(s.windows(2).all(|w| w[0] <= w[1]) && s[0] > 0.0 && s[len - 1] <= 1.0);
        }
    }

    #[test]
    fn channel_orders_are_permutations() {
        for ch in 1..=8usize {
            let order = wav_order(ch);
            let mut seen: Vec<usize> = (0..ch).map(|i| order.get(i).copied().unwrap_or(i)).collect();
            seen.sort_unstable();
            assert_eq!(seen, (0..ch).collect::<Vec<_>>(), "{ch} channels");
        }
        assert_eq!(wav_order(6), &[0, 2, 1, 5, 3, 4], "FL FC FR BL BR LFE becomes FL FR FC LFE BL BR");
    }

    #[test]
    fn the_headers_of_a_real_file_parse() {
        let stream = ogg::read_stream(&fixture("tone.ogg")).unwrap();
        let ident = parse_ident(&stream.packets[0].data).unwrap();
        assert_eq!((ident.channels, ident.sample_rate), (1, 22050));
        let setup = parse_setup(&stream.packets[2].data, 1).unwrap();
        assert!(!setup.codebooks.is_empty() && !setup.floors.is_empty() && !setup.modes.is_empty());
    }

    #[test]
    fn damaged_headers_are_errors_not_panics() {
        let stream = ogg::read_stream(&fixture("tone.ogg")).unwrap();
        let (id, setup) = (stream.packets[0].data.clone(), stream.packets[2].data.clone());
        for i in 0..id.len() {
            for v in [0u8, 0xFF, 0x7F] {
                let mut d = id.clone();
                d[i] = v;
                let _ = parse_ident(&d);
            }
        }
        for i in (0..setup.len()).step_by(2) {
            for v in [0u8, 0xFF, 0x55] {
                let mut d = setup.clone();
                d[i] = v;
                let _ = parse_setup(&d, 1);
            }
        }
        for n in 0..setup.len() {
            let _ = parse_setup(&setup[..n], 1);
        }
    }

    /// The shift (in frames) at which `theirs` best lines up with `ours`: theirs[t + lag] is closest to ours[t].
    fn best_lag(ours: &AudioBuffer, theirs: &AudioBuffer) -> isize {
        let ch = ours.channels() as usize;
        let start = (ours.frames() / 4).min(3000);
        let len = (ours.frames() / 4).min(4096);
        let mut best = (f64::MAX, 0isize);
        for lag in -800isize..=800 {
            let mut sum = 0.0f64;
            for t in start..start + len {
                let u = t as isize + lag;
                if u < 0 || u as usize >= theirs.frames() {
                    sum = f64::MAX;
                    break;
                }
                for c in 0..ch {
                    let d = (ours.samples()[t * ch + c] - theirs.samples()[u as usize * ch + c]) as f64;
                    sum += d * d;
                }
            }
            if sum < best.0 {
                best = (sum, lag);
            }
        }
        best.1
    }

    /// Decode `ogg`, check its length is the declared one, and return (the shift ffmpeg's output has from ours, how far
    /// the samples are from ffmpeg's at that shift). ffmpeg does not follow the declared length exactly, so its output
    /// starts or ends a little differently; what matters is that the two agree sample for sample once lined up.
    fn compare(ogg: &str, reference: &str, declared_frames: usize) -> (isize, f32) {
        let ours = decode_ogg_vorbis(&fixture(ogg)).unwrap_or_else(|e| panic!("{ogg}: {e}"));
        let theirs = crate::audio::decode::decode(&fixture(reference)).unwrap();
        assert_eq!((ours.sample_rate(), ours.channels()), (theirs.sample_rate(), theirs.channels()), "{ogg}");
        assert_eq!(ours.frames(), declared_frames, "{ogg}: the length the file declares");
        let lag = best_lag(&ours, &theirs);
        let ch = ours.channels() as usize;
        let mut worst = 0.0f32;
        let mut compared = 0usize;
        // the references went through integers, which clip: a lossy codec's overshoot past full scale does not survive that
        let clip = |x: f32| x.clamp(-1.0, 1.0);
        for t in 0..ours.frames() {
            let u = t as isize + lag;
            if u < 0 || u as usize >= theirs.frames() {
                continue;
            }
            compared += 1;
            for c in 0..ch {
                worst = worst.max((clip(ours.samples()[t * ch + c]) - theirs.samples()[u as usize * ch + c]).abs());
            }
        }
        assert_eq!(lag, 0, "{ogg}: our output must start exactly where ffmpeg's does");
        eprintln!("{ogg:22} {:7} frames x {} ch: ffmpeg's output is shifted by {lag:4} frames ({} frames compared); worst difference {worst:e}", ours.frames(), ch, compared);
        assert!(compared + 3000 > ours.frames(), "{ogg}: only {compared} of {} frames overlap", ours.frames());
        (lag, worst)
    }

    #[test]
    fn every_test_file_decodes_to_what_ffmpeg_decodes() {
        let cases = [
            ("tone.ogg", "reference_ogg.wav", 11025),
            ("stereo_44k.ogg", "reference_stereo_ogg.wav", 22050),
            ("vorbis_q-1.ogg", "reference_vorbis_q-1.flac", 11025),
            ("vorbis_q3.ogg", "reference_vorbis_q3.flac", 11025),
            ("vorbis_q10.ogg", "reference_vorbis_q10.flac", 11025),
            ("vorbis_clicks.ogg", "reference_vorbis_clicks.flac", 52920),
            ("vorbis_long.ogg", "reference_vorbis_long.flac", 110250),
            ("vorbis_6ch.ogg", "reference_vorbis_6ch.flac", 24000),
            ("vorbis_8k.ogg", "reference_vorbis_8k.flac", 8000),
        ];
        let results: Vec<(&str, isize, f32)> = cases
            .iter()
            .map(|&(o, r, n)| {
                let (lag, worst) = compare(o, r, n);
                (o, lag, worst)
            })
            .collect();
        for (name, _lag, worst) in results {
            assert!(worst <= 2e-6, "{name}: differs from ffmpeg by {worst} (float rounding alone is about 5e-7)");
        }
    }

    /// Recompute every page checksum, so damage made to a page's contents is not simply rejected by the Ogg layer.
    fn fix_checksums(data: &mut [u8]) {
        let mut pos = 0;
        while pos + 27 <= data.len() && &data[pos..pos + 4] == b"OggS" {
            let segments = data[pos + 26] as usize;
            if pos + 27 + segments > data.len() {
                return;
            }
            let end =
                pos + 27 + segments + data[pos + 27..pos + 27 + segments].iter().map(|&l| l as usize).sum::<usize>();
            if end > data.len() {
                return;
            }
            let crc = ogg::page_crc(&data[pos..end]);
            data[pos + 22..pos + 26].copy_from_slice(&crc.to_le_bytes());
            pos = end;
        }
    }

    #[test]
    fn damage_that_gets_past_the_checksums_never_panics() {
        for (name, step) in [
            ("tone.ogg", 17),
            ("vorbis_8k.ogg", 13),
            ("vorbis_q10.ogg", 37),
            ("stereo_44k.ogg", 41),
            ("vorbis_clicks.ogg", 97),
        ] {
            let good = fixture(name);
            let mut decoded_something = 0;
            for i in (0..good.len()).step_by(step) {
                for v in [0x00u8, 0xFF, 0x5A] {
                    let mut d = good.clone();
                    d[i] = v;
                    fix_checksums(&mut d);
                    decoded_something += decode_ogg_vorbis(&d).is_ok() as usize;
                    // an error or audio, never a panic
                }
            }
            assert!(
                decoded_something > 0,
                "{name}: nothing at all survived damage, so the damage never reached the audio decoder"
            );
        }
    }

    #[test]
    fn cut_short_files_give_the_audio_that_was_there() {
        let good = fixture("vorbis_long.ogg");
        let whole = decode_ogg_vorbis(&good).unwrap();
        let cut = decode_ogg_vorbis(&good[..good.len() * 2 / 3]).unwrap();
        assert!(
            cut.frames() > 10_000 && cut.frames() < whole.frames(),
            "{} of {} frames",
            cut.frames(),
            whole.frames()
        );
        assert_eq!(&whole.samples()[..cut.samples().len() - 2 * 2048], &cut.samples()[..cut.samples().len() - 2 * 2048], "what was decoded is exactly the start of the whole (but the last block, which needs its successor, may differ)");
        assert!(decode_ogg_vorbis(&good[..200]).is_err());
    }

    #[test]
    fn streams_that_are_not_vorbis_say_what_they_are() {
        assert!(decode_ogg_vorbis(&fixture("tone.opus")).unwrap_err().message.contains("Opus"));
        assert!(decode_ogg_vorbis(&ogg::tests::page(1, 2, 0, &[b"\x7fFLAC and so on"]))
            .unwrap_err()
            .message
            .contains("FLAC"));
        assert!(decode_ogg_vorbis(&ogg::tests::page(1, 2, 0, &[b"something else entirely"]))
            .unwrap_err()
            .message
            .contains("not Vorbis"));
        assert!(decode_ogg_vorbis(&ogg::tests::page(1, 2, 0, &[b"\x01vorbis"]))
            .unwrap_err()
            .message
            .contains("headers"));
    }

    // ---- ground truth that does not depend on ffmpeg: the files are known tones starting at phase 0

    fn max_error_against_sine(name: &str, tones: &[(f64, f64)]) -> f64 {
        let b = decode_ogg_vorbis(&fixture(name)).unwrap();
        let ch = b.channels() as usize;
        assert_eq!(ch, tones.len());
        let rate = b.sample_rate() as f64;
        let mut worst = 0.0f64;
        for t in 0..b.frames() {
            for (c, &(freq, amp)) in tones.iter().enumerate() {
                let want = amp * (2.0 * PI * freq * t as f64 / rate).sin();
                worst = worst.max((b.samples()[t * ch + c] as f64 - want).abs());
            }
        }
        worst
    }

    #[test]
    fn the_decoded_tones_are_the_tones_that_were_encoded() {
        // 440 Hz at half scale from sample 0: this checks the start alignment, the level and the pitch all at once, with
        // only the lossy codec's own error left (a misalignment of even one sample would add about 0.06)
        for (name, limit) in [("tone.ogg", 0.03), ("vorbis_q3.ogg", 0.03), ("vorbis_q10.ogg", 0.03)] {
            let worst = max_error_against_sine(name, &[(440.0, 0.5)]);
            eprintln!("{name}: worst error against the true sine {worst:.4}");
            assert!(worst < limit, "{name}: {worst}");
        }
        let worst = max_error_against_sine("stereo_44k.ogg", &[(440.0, 0.5), (880.0, 0.5)]);
        eprintln!("stereo_44k.ogg: worst error against the true sines {worst:.4}");
        assert!(worst < 0.03, "{worst}");
    }

    // ---- codebooks built by hand, checked against vectors worked out from the specification

    struct Bits {
        bytes: Vec<u8>,
        n: usize,
    }

    impl Bits {
        fn new() -> Self {
            Bits { bytes: Vec::new(), n: 0 }
        }
        fn put(&mut self, value: u32, bits: u32) -> &mut Self {
            for i in 0..bits {
                if self.n % 8 == 0 {
                    self.bytes.push(0);
                }
                *self.bytes.last_mut().unwrap() |= (((value >> i) & 1) as u8) << (self.n % 8);
                self.n += 1;
            }
            self
        }
    }

    /// A codebook with `entries` entries all of the same length, and a lookup table.
    fn hand_built(entries: u32, dims: u32, len: u32, lookup: u32, sequence: bool, multiplicands: &[u32]) -> Codebook {
        let mut b = Bits::new();
        b.put(0x56_4342, 24).put(dims, 16).put(entries, 24).put(0, 1).put(0, 1); // not ordered, not sparse
        for _ in 0..entries {
            b.put(len - 1, 5);
        }
        b.put(lookup, 4).put(0, 32); // the minimum value: 0.0
        b.put((788 << 21) | 1, 32); // the step: 1.0
        b.put(3, 4).put(sequence as u32, 1); // 4-bit multiplicands
        for &m in multiplicands {
            b.put(m, 4);
        }
        parse_codebook(&mut Reader::new(&b.bytes), &mut 0).unwrap()
    }

    #[test]
    fn lattice_codebooks_have_the_vectors_the_spec_describes() {
        // 4 entries of 2 dimensions: the lattice has 2 values per dimension; entry e uses digit i of e (base 2)
        let plain = hand_built(4, 2, 2, 1, false, &[1, 2]);
        assert_eq!(plain.vectors, vec![1.0, 1.0, 2.0, 1.0, 1.0, 2.0, 2.0, 2.0]);
        // with the running sum each value also adds the one before it
        let summed = hand_built(4, 2, 2, 1, true, &[1, 2]);
        assert_eq!(summed.vectors, vec![1.0, 2.0, 2.0, 3.0, 1.0, 3.0, 2.0, 4.0]);
    }

    #[test]
    fn directly_listed_codebooks_have_the_vectors_the_spec_describes() {
        // 2 entries of 2 dimensions, each number listed: [1, 2] and [3, 4]
        let plain = hand_built(2, 2, 1, 2, false, &[1, 2, 3, 4]);
        assert_eq!(plain.vectors, vec![1.0, 2.0, 3.0, 4.0]);
        let summed = hand_built(2, 2, 1, 2, true, &[1, 2, 3, 4]);
        assert_eq!(summed.vectors, vec![1.0, 3.0, 3.0, 7.0], "[1, 1+2] and [3, 3+4]");
        assert_eq!(summed.vector(1), Some(&[3.0, 7.0][..]));
        assert_eq!(summed.vector(2), None);
    }

    #[test]
    fn a_codebook_with_a_value_range_scales_and_offsets_its_vectors() {
        let mut b = Bits::new();
        b.put(0x56_4342, 24).put(1, 16).put(2, 24).put(0, 1).put(0, 1).put(0, 5).put(0, 5);
        b.put(2, 4);
        b.put((789 << 21) | 1, 32); // minimum: 2.0
        b.put((787 << 21) | 1, 32); // step: 0.5
        b.put(3, 4).put(0, 1).put(4, 4).put(6, 4);
        let book = parse_codebook(&mut Reader::new(&b.bytes), &mut 0).unwrap();
        assert_eq!(book.vectors, vec![2.0 + 4.0 * 0.5, 2.0 + 6.0 * 0.5]);
    }

    /// Add `by` to every page's position (the way a stream cut from a longer recording has them), keeping checksums valid.
    fn shift_positions(data: &mut [u8], by: i64) {
        let mut pos = 0;
        while pos + 27 <= data.len() && &data[pos..pos + 4] == b"OggS" {
            let segments = data[pos + 26] as usize;
            let end =
                pos + 27 + segments + data[pos + 27..pos + 27 + segments].iter().map(|&l| l as usize).sum::<usize>();
            let g = i64::from_le_bytes(data[pos + 6..pos + 14].try_into().unwrap());
            if g != -1 {
                data[pos + 6..pos + 14].copy_from_slice(&(g + by).to_le_bytes());
            }
            pos = end;
        }
        fix_checksums(data);
    }

    #[test]
    fn a_stream_cut_from_a_longer_one_is_read_from_its_start() {
        let good = fixture("vorbis_long.ogg");
        let whole = decode_ogg_vorbis(&good).unwrap();
        let mut cut = good.clone();
        shift_positions(&mut cut, 1_000_000);
        assert_eq!(decode_ogg_vorbis(&cut).unwrap(), whole, "positions that start at a million give the same audio");
        // and a short file's single page, which is also its last, does not move the start
        let mut short = fixture("tone.ogg");
        shift_positions(&mut short, 0);
        assert_eq!(decode_ogg_vorbis(&short).unwrap().frames(), 11025);
    }
}
