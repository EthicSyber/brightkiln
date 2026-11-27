//! A hand builder of PSD and PSB files for tests: every part of the layout written as the spec gives it, with
//! the knobs damaged and hostile files need (compressions, lengths, layer records, tagged blocks, the layer info
//! in `Lr16`, PSB's long lengths).

#![allow(dead_code)]

use brightkiln::compress::{deflate_with, DeflateOptions, Format as Wrap};

/// A channel: its id and its samples, big-endian, row after row.
#[derive(Clone, Debug)]
pub struct PChannel {
    pub id: i16,
    pub plane: Vec<u8>,
    /// 0 raw, 1 run-length, 2 ZIP, 3 ZIP with prediction.
    pub comp: u16,
}

#[derive(Clone, Debug)]
pub struct PMask {
    /// Top, left, bottom, right.
    pub rect: [i32; 4],
    pub default: u8,
    pub flags: u8,
    /// The real user mask's flags, background and rectangle.
    pub real: Option<(u8, u8, [i32; 4])>,
    /// The mask parameters' flag byte and values, written after the rest when `flags` has bit 4.
    pub params: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct PLayer {
    pub name: Vec<u8>,
    /// Top, left, bottom, right.
    pub rect: [i32; 4],
    pub channels: Vec<PChannel>,
    pub blend: [u8; 4],
    pub opacity: u8,
    pub clipping: u8,
    pub flags: u8,
    pub mask: Option<PMask>,
    pub ranges: Vec<u8>,
    pub blocks: Vec<([u8; 4], Vec<u8>)>,
}

impl PLayer {
    /// An empty normal layer.
    pub fn new(name: &str) -> PLayer {
        PLayer {
            name: name.as_bytes().to_vec(),
            rect: [0; 4],
            channels: Vec::new(),
            blend: *b"norm",
            opacity: 255,
            clipping: 0,
            flags: 8,
            mask: None,
            ranges: vec![0, 0, 255, 255, 0, 0, 255, 255],
            blocks: Vec::new(),
        }
    }

    /// A layer of 8-bit RGBA pixels (`px` row after row) at `(x, y)`.
    pub fn rgba8(name: &str, x: i32, y: i32, w: u32, h: u32, px: &[u8], comp: u16) -> PLayer {
        let mut l = PLayer::new(name);
        l.rect = [y, x, y + h as i32, x + w as i32];
        let n = (w * h) as usize;
        for (id, c) in [(-1i16, 3usize), (0, 0), (1, 1), (2, 2)] {
            let plane: Vec<u8> = (0..n).map(|i| px[i * 4 + c]).collect();
            l.channels.push(PChannel { id, plane, comp });
        }
        l
    }

    /// The same at 16 bits (`px` native-endian samples as the library gives them).
    pub fn rgba16(name: &str, x: i32, y: i32, w: u32, h: u32, px: &[u16], comp: u16) -> PLayer {
        let mut l = PLayer::new(name);
        l.rect = [y, x, y + h as i32, x + w as i32];
        let n = (w * h) as usize;
        for (id, c) in [(-1i16, 3usize), (0, 0), (1, 1), (2, 2)] {
            let plane: Vec<u8> = (0..n).flat_map(|i| px[i * 4 + c].to_be_bytes()).collect();
            l.channels.push(PChannel { id, plane, comp });
        }
        l
    }

    /// A tagged block.
    pub fn block(mut self, key: &[u8; 4], data: Vec<u8>) -> PLayer {
        self.blocks.push((*key, data));
        self
    }

    /// The Unicode name block (`luni`).
    pub fn unicode(self, name: &str) -> PLayer {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut d = (units.len() as u32).to_be_bytes().to_vec();
        for u in units {
            d.extend(u.to_be_bytes());
        }
        if !d.len().is_multiple_of(4) {
            d.extend([0, 0]);
        }
        self.block(b"luni", d)
    }

    /// A section divider (`lsct`): 1 or 2 a group's own record (with its blend key), 3 the group's bottom.
    pub fn divider(self, t: u32, key: Option<&[u8; 4]>) -> PLayer {
        let mut d = t.to_be_bytes().to_vec();
        if let Some(k) = key {
            d.extend(b"8BIM");
            d.extend(k);
        }
        self.block(b"lsct", d)
    }
}

#[derive(Clone, Debug)]
pub struct PFile {
    /// 1 PSD, 2 PSB.
    pub version: u16,
    pub width: u32,
    pub height: u32,
    pub depth: u16,
    pub mode: u16,
    pub channels: u16,
    pub colour_data: Vec<u8>,
    pub resources: Vec<(u16, Vec<u8>)>,
    pub layers: Vec<PLayer>,
    /// A negative layer count: the first extra channel of the flattened image is its transparency.
    pub merged_alpha: bool,
    /// The layer info in an `Lr16` block (as Photoshop writes 16-bit files), the layer info itself left empty.
    pub lr16: bool,
    pub global_blocks: Vec<([u8; 4], Vec<u8>)>,
    /// The flattened image's planes (big-endian samples), one per channel.
    pub image: Vec<Vec<u8>>,
    pub image_comp: u16,
    /// Cut the file to this many bytes.
    pub cut: Option<usize>,
}

impl PFile {
    /// An RGB 8-bit file of no layers whose flattened image is `planes`.
    pub fn new(w: u32, h: u32, depth: u16, mode: u16, image: Vec<Vec<u8>>) -> PFile {
        PFile {
            version: 1,
            width: w,
            height: h,
            depth,
            mode,
            channels: image.len() as u16,
            colour_data: Vec::new(),
            resources: Vec::new(),
            layers: Vec::new(),
            merged_alpha: false,
            lr16: false,
            global_blocks: Vec::new(),
            image,
            image_comp: 0,
            cut: None,
        }
    }
}

/// PackBits, one row: runs of 3 or more repeated, literals otherwise.
pub fn packbits(row: &[u8], out: &mut Vec<u8>) {
    let n = row.len();
    let mut i = 0;
    while i < n {
        let mut run = 1;
        while i + run < n && run < 128 && row[i + run] == row[i] {
            run += 1;
        }
        if run >= 3 {
            out.push((257 - run) as u8);
            out.push(row[i]);
            i += run;
            continue;
        }
        let start = i;
        while i < n && i - start < 128 {
            if i + 2 < n && row[i] == row[i + 1] && row[i] == row[i + 2] {
                break;
            }
            i += 1;
        }
        out.push((i - start - 1) as u8);
        out.extend_from_slice(&row[start..i]);
    }
}

pub fn row_bytes(w: u32, depth: u16) -> usize {
    match depth {
        1 => (w as usize).div_ceil(8),
        d => w as usize * (d as usize / 8),
    }
}

fn zlib(d: &[u8]) -> Vec<u8> {
    deflate_with(d, &DeflateOptions::new(Wrap::Zlib)).unwrap()
}

/// Rows of a plane with each row's differences (8 or 16 bits).
pub fn predict(plane: &[u8], rb: usize, depth: u16) -> Vec<u8> {
    let mut out = plane.to_vec();
    if rb == 0 {
        return out;
    }
    for row in out.chunks_mut(rb) {
        if depth == 16 {
            let v: Vec<u16> = row.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            for (i, s) in row.chunks_mut(2).enumerate() {
                let d = if i == 0 { v[0] } else { v[i].wrapping_sub(v[i - 1]) };
                s.copy_from_slice(&d.to_be_bytes());
            }
        } else {
            for i in (1..row.len()).rev() {
                row[i] = row[i].wrapping_sub(row[i - 1]);
            }
        }
    }
    out
}

/// A channel's data: the compression field, then the samples (`rows` rows of `rb` bytes; several planes one after
/// another for the flattened image, whose run-length counts all come first).
pub fn channel(planes: &[&[u8]], rb: usize, rows: usize, comp: u16, depth: u16, psb: bool) -> Vec<u8> {
    let mut out = comp.to_be_bytes().to_vec();
    match comp {
        0 => {
            for p in planes {
                out.extend_from_slice(p);
            }
        }
        1 => {
            let mut counts = Vec::new();
            let mut body = Vec::new();
            for p in planes {
                for y in 0..rows {
                    let mut r = Vec::new();
                    packbits(&p[y * rb..(y + 1) * rb], &mut r);
                    if psb {
                        counts.extend((r.len() as u32).to_be_bytes());
                    } else {
                        counts.extend((r.len() as u16).to_be_bytes());
                    }
                    body.extend(r);
                }
            }
            out.extend(counts);
            out.extend(body);
        }
        2 => out.extend(zlib(&planes.concat())),
        3 => {
            let all: Vec<u8> = planes.iter().flat_map(|p| predict(p, rb, depth)).collect();
            out.extend(zlib(&all));
        }
        _ => {}
    }
    out
}

fn len(out: &mut Vec<u8>, n: u64, long: bool) {
    if long {
        out.extend(n.to_be_bytes());
    } else {
        out.extend((n as u32).to_be_bytes());
    }
}

const LONG_KEYS: [&[u8; 4]; 6] = [b"Lr16", b"Lr32", b"Layr", b"Mt16", b"Mtrn", b"LMsk"];

fn blocks(out: &mut Vec<u8>, bl: &[([u8; 4], Vec<u8>)], psb: bool, pad: usize) {
    for (k, d) in bl {
        out.extend(b"8BIM");
        out.extend(k);
        let mut d = d.clone();
        while !d.len().is_multiple_of(pad) {
            d.push(0);
        }
        len(out, d.len() as u64, psb && LONG_KEYS.contains(&k));
        out.extend(d);
    }
}

fn layer_info(f: &PFile) -> Vec<u8> {
    let psb = f.version == 2;
    let mut recs = Vec::new();
    let mut data = Vec::new();
    for l in &f.layers {
        let w = (l.rect[3] - l.rect[1]).max(0) as u32;
        let h = (l.rect[2] - l.rect[0]).max(0) as usize;
        for r in l.rect {
            recs.extend(r.to_be_bytes());
        }
        recs.extend((l.channels.len() as u16).to_be_bytes());
        let mut chans = Vec::new();
        for c in &l.channels {
            let (cw, ch) = match (c.id, &l.mask) {
                (-2, Some(m)) => ((m.rect[3] - m.rect[1]) as u32, (m.rect[2] - m.rect[0]) as usize),
                (-3, Some(PMask { real: Some((_, _, r)), .. })) => ((r[3] - r[1]) as u32, (r[2] - r[0]) as usize),
                _ => (w, h),
            };
            let rb = row_bytes(cw, f.depth);
            let d = if c.plane.is_empty() {
                c.comp.to_be_bytes().to_vec()
            } else {
                channel(&[&c.plane], rb, ch, c.comp, f.depth, psb)
            };
            recs.extend(c.id.to_be_bytes());
            len(&mut recs, d.len() as u64, psb);
            chans.push(d);
        }
        recs.extend(b"8BIM");
        recs.extend(l.blend);
        recs.extend([l.opacity, l.clipping, l.flags, 0]);
        let mut extra = Vec::new();
        match &l.mask {
            None => extra.extend(0u32.to_be_bytes()),
            Some(m) => {
                let mut md = Vec::new();
                for r in m.rect {
                    md.extend(r.to_be_bytes());
                }
                md.extend([m.default, m.flags]);
                if let Some((rf, rb, rr)) = m.real {
                    md.extend([rf, rb]);
                    for r in rr {
                        md.extend(r.to_be_bytes());
                    }
                }
                md.extend(&m.params);
                if md.len() < 20 {
                    md.resize(20, 0);
                }
                extra.extend((md.len() as u32).to_be_bytes());
                extra.extend(md);
            }
        }
        extra.extend((l.ranges.len() as u32).to_be_bytes());
        extra.extend(&l.ranges);
        extra.push(l.name.len() as u8);
        extra.extend(&l.name);
        extra.extend(std::iter::repeat_n(0, (4 - (1 + l.name.len()) % 4) % 4));
        blocks(&mut extra, &l.blocks, psb, 2);
        recs.extend((extra.len() as u32).to_be_bytes());
        recs.extend(extra);
        for c in chans {
            data.extend(c);
        }
    }
    let mut info = Vec::new();
    let count = f.layers.len() as i16;
    info.extend((if f.merged_alpha { -count } else { count }).to_be_bytes());
    info.extend(recs);
    info.extend(data);
    if info.len() % 2 == 1 {
        info.push(0);
    }
    info
}

/// The file's bytes.
pub fn build(f: &PFile) -> Vec<u8> {
    let psb = f.version == 2;
    let mut out = b"8BPS".to_vec();
    out.extend(f.version.to_be_bytes());
    out.extend([0; 6]);
    out.extend(f.channels.to_be_bytes());
    out.extend(f.height.to_be_bytes());
    out.extend(f.width.to_be_bytes());
    out.extend(f.depth.to_be_bytes());
    out.extend(f.mode.to_be_bytes());
    out.extend((f.colour_data.len() as u32).to_be_bytes());
    out.extend(&f.colour_data);
    let mut res = Vec::new();
    for (id, d) in &f.resources {
        res.extend(b"8BIM");
        res.extend(id.to_be_bytes());
        res.extend([0, 0]);
        res.extend((d.len() as u32).to_be_bytes());
        res.extend(d);
        if d.len() % 2 == 1 {
            res.push(0);
        }
    }
    out.extend((res.len() as u32).to_be_bytes());
    out.extend(res);
    let mut lm = Vec::new();
    let has_layers = !f.layers.is_empty();
    let mut global = f.global_blocks.clone();
    if has_layers && !f.lr16 {
        let info = layer_info(f);
        len(&mut lm, info.len() as u64, psb);
        lm.extend(info);
    } else {
        len(&mut lm, 0, psb);
        if has_layers {
            global.insert(0, (*b"Lr16", layer_info(f)));
        }
    }
    lm.extend(0u32.to_be_bytes()); // global layer mask info
    blocks(&mut lm, &global, psb, 4);
    if has_layers || !global.is_empty() {
        len(&mut out, lm.len() as u64, psb);
        out.extend(lm);
    } else {
        len(&mut out, 0, psb);
    }
    let rb = row_bytes(f.width, f.depth);
    let planes: Vec<&[u8]> = f.image.iter().map(|p| p.as_slice()).collect();
    out.extend(channel(&planes, rb, f.height as usize, f.image_comp, f.depth, psb));
    if let Some(n) = f.cut {
        out.truncate(n);
    }
    out
}

/// Planes of an 8-bit interleaved picture of `n` channels.
pub fn planes8(px: &[u8], n: usize) -> Vec<Vec<u8>> {
    (0..n).map(|c| px.iter().skip(c).step_by(n).copied().collect()).collect()
}

/// A small test picture: `w` x `h` RGBA with every channel varying and partly transparent pixels.
pub fn picture(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let k = x.wrapping_mul(7).wrapping_add(y.wrapping_mul(13)).wrapping_add(seed.wrapping_mul(31));
            v.extend([
                (k * 3) as u8,
                (k * 5 + 40) as u8,
                if x.is_multiple_of(3) { 9 } else { (k * 11) as u8 },
                if (x + y).is_multiple_of(4) { 255 } else { (k * 17) as u8 },
            ]);
        }
    }
    v
}
