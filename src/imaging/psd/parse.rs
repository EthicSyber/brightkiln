//! The layout of a PSD or PSB file: the header, the colour mode data, the image resources, the layer and mask
//! section (layer records, their channels' data, the global tagged blocks) and the flattened image's data. Every
//! part is a slice of the file's bytes with its offset; nothing is decoded here but the structure.

use super::{soft, Warnings};
use crate::imaging::ImagingError;

/// The colour modes of the header.
pub(crate) const BITMAP: u16 = 0;
pub(crate) const GREY: u16 = 1;
pub(crate) const INDEXED: u16 = 2;
pub(crate) const RGB: u16 = 3;
pub(crate) const CMYK: u16 = 4;
pub(crate) const MULTICHANNEL: u16 = 7;
pub(crate) const DUOTONE: u16 = 8;
pub(crate) const LAB: u16 = 9;

/// The file header.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Header {
    /// 1 for PSD, 2 for PSB.
    pub(crate) version: u16,
    pub(crate) channels: u16,
    pub(crate) height: u32,
    pub(crate) width: u32,
    /// Bits per sample: 1, 8, 16 or 32.
    pub(crate) depth: u16,
    pub(crate) mode: u16,
}

impl Header {
    pub(crate) fn psb(&self) -> bool {
        self.version == 2
    }

    /// The colour channels of the mode (the rest are transparency, alpha or spot channels).
    pub(crate) fn colour_channels(&self) -> u16 {
        match self.mode {
            RGB | LAB => 3,
            CMYK => 4,
            MULTICHANNEL => self.channels,
            _ => 1,
        }
    }
}

/// The name of a colour mode, for messages.
pub(crate) fn mode_name(m: u16) -> &'static str {
    match m {
        BITMAP => "bitmap",
        GREY => "greyscale",
        INDEXED => "indexed",
        RGB => "RGB",
        CMYK => "CMYK",
        MULTICHANNEL => "multichannel",
        DUOTONE => "duotone",
        LAB => "Lab",
        _ => "unknown",
    }
}

/// A byte reader over the whole file that never reads past `end`; offsets are the file's.
#[derive(Clone, Copy)]
pub(crate) struct Cur<'a> {
    pub(crate) b: &'a [u8],
    pub(crate) pos: usize,
    pub(crate) end: usize,
}

pub(crate) fn cut(what: &str, at: usize) -> ImagingError {
    ImagingError::format(format!("the file is cut short in {what}")).at(at as u64)
}

impl<'a> Cur<'a> {
    pub(crate) fn new(b: &'a [u8], pos: usize, end: usize) -> Cur<'a> {
        Cur { b, pos, end: end.min(b.len()) }
    }

    pub(crate) fn left(&self) -> usize {
        self.end.saturating_sub(self.pos)
    }

    pub(crate) fn take(&mut self, n: usize, what: &str) -> Result<&'a [u8], ImagingError> {
        if n > self.left() {
            return Err(cut(what, self.pos));
        }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub(crate) fn skip(&mut self, n: usize, what: &str) -> Result<(), ImagingError> {
        self.take(n, what).map(|_| ())
    }

    pub(crate) fn u8(&mut self, what: &str) -> Result<u8, ImagingError> {
        Ok(self.take(1, what)?[0])
    }

    pub(crate) fn u16(&mut self, what: &str) -> Result<u16, ImagingError> {
        let s = self.take(2, what)?;
        Ok(u16::from_be_bytes([s[0], s[1]]))
    }

    pub(crate) fn i16(&mut self, what: &str) -> Result<i16, ImagingError> {
        Ok(self.u16(what)? as i16)
    }

    pub(crate) fn u32(&mut self, what: &str) -> Result<u32, ImagingError> {
        let s = self.take(4, what)?;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub(crate) fn i32(&mut self, what: &str) -> Result<i32, ImagingError> {
        Ok(self.u32(what)? as i32)
    }

    pub(crate) fn u64(&mut self, what: &str) -> Result<u64, ImagingError> {
        let s = self.take(8, what)?;
        Ok(u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
    }

    /// A length field of 4 bytes, or 8 when `long`.
    pub(crate) fn len(&mut self, long: bool, what: &str) -> Result<u64, ImagingError> {
        if long {
            self.u64(what)
        } else {
            self.u32(what).map(u64::from)
        }
    }

    /// Whether the next four bytes are a tagged block's signature.
    fn at_signature(&self) -> bool {
        self.left() >= 4 && matches!(&self.b[self.pos..self.pos + 4], b"8BIM" | b"8B64")
    }
}

/// A slice of the file with its offset.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Span<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) at: usize,
}

/// One image resource.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Resource<'a> {
    pub(crate) id: u16,
    pub(crate) data: Span<'a>,
}

/// One tagged block ("additional layer information").
#[derive(Clone, Copy, Debug)]
pub(crate) struct Block<'a> {
    pub(crate) key: [u8; 4],
    pub(crate) data: Span<'a>,
}

/// One channel of a layer: its id (0, 1, 2, ... colour; -1 transparency; -2 the user mask; -3 the real user mask)
/// and its data (the compression field first; shorter when the file ended inside it).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Channel<'a> {
    pub(crate) id: i16,
    pub(crate) data: Span<'a>,
}

/// A layer's mask data block.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MaskData {
    pub(crate) rect: [i32; 4],
    pub(crate) default: u8,
    pub(crate) flags: u8,
    /// The real user mask's flags, background and rectangle (when the layer has a -3 channel).
    pub(crate) real: Option<(u8, u8, [i32; 4])>,
    /// The user mask's density (0 to 255) and feather, when given.
    pub(crate) density: Option<u8>,
    pub(crate) feather: Option<f64>,
}

/// A layer record and its channels.
#[derive(Clone, Debug)]
pub(crate) struct Record<'a> {
    pub(crate) at: usize,
    /// Top, left, bottom, right.
    pub(crate) rect: [i32; 4],
    pub(crate) channels: Vec<Channel<'a>>,
    pub(crate) blend: [u8; 4],
    pub(crate) opacity: u8,
    pub(crate) clipping: u8,
    pub(crate) flags: u8,
    pub(crate) mask: Option<MaskData>,
    pub(crate) ranges: &'a [u8],
    pub(crate) name: &'a [u8],
    pub(crate) blocks: Vec<Block<'a>>,
}

impl<'a> Record<'a> {
    pub(crate) fn block(&self, key: &[u8; 4]) -> Option<&Block<'a>> {
        self.blocks.iter().find(|b| &b.key == key)
    }
}

/// The layer records, bottom first, and whether the flattened image's first extra channel is its transparency
/// (a negative layer count).
#[derive(Clone, Debug, Default)]
pub(crate) struct Layers<'a> {
    pub(crate) records: Vec<Record<'a>>,
    pub(crate) merged_alpha: bool,
}

/// A whole file's structure.
#[derive(Clone, Debug)]
pub(crate) struct File<'a> {
    pub(crate) header: Header,
    pub(crate) colour_data: Span<'a>,
    pub(crate) resources: Vec<Resource<'a>>,
    pub(crate) layers: Option<Layers<'a>>,
    /// The global tagged blocks after the layer information.
    pub(crate) blocks: Vec<Block<'a>>,
    /// The flattened image's data (its compression field first); `None` when the file ends before it.
    pub(crate) image: Option<Span<'a>>,
    /// The layer count as the file gives it (negative: the flattened image's first extra channel is its
    /// transparency); 0 without layer info.
    pub(crate) layer_count: i16,
}

impl<'a> File<'a> {
    pub(crate) fn resource(&self, id: u16) -> Option<&Resource<'a>> {
        self.resources.iter().find(|r| r.id == id)
    }

    /// Whether the file has layer records (read).
    pub(crate) fn has_layers(&self) -> bool {
        self.layers.as_ref().is_some_and(|l| !l.records.is_empty())
    }
}

/// Tagged blocks whose length takes 8 bytes in PSB files.
fn long_key(k: &[u8; 4]) -> bool {
    matches!(
        k,
        b"LMsk"
            | b"Lr16"
            | b"Lr32"
            | b"Layr"
            | b"Mt16"
            | b"Mt32"
            | b"Mtrn"
            | b"Alph"
            | b"FMsk"
            | b"lnk2"
            | b"lnk3"
            | b"lnkE"
            | b"FEid"
            | b"FXid"
            | b"PxSD"
            | b"pths"
            | b"extd"
            | b"exPr"
            | b"cinf"
            | b"artd"
    )
}

/// Whether `bytes` start like a PSD or PSB file.
pub(crate) fn detect(bytes: &[u8]) -> bool {
    bytes.len() >= 6 && bytes.starts_with(b"8BPS") && matches!(&bytes[4..6], [0, 1] | [0, 2])
}

/// The header alone (26 bytes).
pub(crate) fn header(bytes: &[u8], strict: bool, w: &mut Warnings) -> Result<Header, ImagingError> {
    let mut c = Cur::new(bytes, 0, bytes.len());
    if !bytes.starts_with(b"8BPS") {
        return Err(ImagingError::format("not a PSD file: no 8BPS signature").at(0));
    }
    c.skip(4, "the header")?;
    let version = c.u16("the header")?;
    if version != 1 && version != 2 {
        return Err(ImagingError::format(format!("PSD version {version} is not 1 (PSD) or 2 (PSB)")).at(4));
    }
    let reserved = c.take(6, "the header")?;
    if reserved.iter().any(|&b| b != 0) {
        soft(strict, w, ImagingError::format("the header's reserved bytes are not zero").at(6))?;
    }
    let channels = c.u16("the header")?;
    if !(1..=56).contains(&channels) {
        return Err(ImagingError::format(format!("{channels} channels (a PSD file has 1 to 56)")).at(12));
    }
    let height = c.u32("the header")?;
    let width = c.u32("the header")?;
    if width == 0 || height == 0 {
        return Err(ImagingError::format("the image has no pixels").at(14));
    }
    let max = if version == 1 { 30_000 } else { 300_000 };
    if width > max || height > max {
        soft(
            strict,
            w,
            ImagingError::format(format!("{width} x {height} pixels is larger than the format allows ({max})")).at(14),
        )?;
    }
    let depth = c.u16("the header")?;
    if !matches!(depth, 1 | 8 | 16 | 32) {
        return Err(ImagingError::format(format!("{depth} bits per sample (PSD has 1, 8, 16 or 32)")).at(22));
    }
    let mode = c.u16("the header")?;
    if !matches!(mode, BITMAP | GREY | INDEXED | RGB | CMYK | MULTICHANNEL | DUOTONE | LAB) {
        return Err(ImagingError::format(format!("unknown colour mode {mode}")).at(24));
    }
    if (mode == BITMAP) != (depth == 1) {
        return Err(ImagingError::format("only bitmap images have 1 bit per sample").at(22));
    }
    let h = Header { version, channels, height, width, depth, mode };
    if h.colour_channels() > channels {
        return Err(ImagingError::format(format!(
            "a {} image needs {} channels, the file has {channels}",
            mode_name(mode),
            h.colour_channels()
        ))
        .at(12));
    }
    Ok(h)
}

/// What [`parse`] needs from the options.
#[derive(Clone, Copy)]
pub(crate) struct ParseOptions {
    pub(crate) strict: bool,
    pub(crate) allow_partial: bool,
    pub(crate) max_layers: usize,
    /// Read the layer and mask section (the flattened image alone does not need it).
    pub(crate) layers: bool,
}

/// A section's length and slice: `[start + width, start + width + len)`, cut to the file with a warning (or an
/// error without `allow_partial`) when it runs past the end.
fn section<'a>(
    c: &mut Cur<'a>,
    long: bool,
    what: &str,
    o: &ParseOptions,
    w: &mut Warnings,
) -> Result<(Span<'a>, bool), ImagingError> {
    let len = c.len(long, what)?;
    let at = c.pos;
    let avail = c.left() as u64;
    if len > avail {
        let e = cut(what, at);
        if !o.allow_partial {
            return Err(e);
        }
        w.push(e);
        let s = Span { data: &c.b[at..c.end], at };
        c.pos = c.end;
        return Ok((s, true));
    }
    let s = Span { data: &c.b[at..at + len as usize], at };
    c.pos += len as usize;
    Ok((s, false))
}

/// The file's structure.
pub(crate) fn parse<'a>(bytes: &'a [u8], o: &ParseOptions, w: &mut Warnings) -> Result<File<'a>, ImagingError> {
    let header = header(bytes, o.strict, w)?;
    let psb = header.psb();
    let mut c = Cur::new(bytes, 26, bytes.len());
    if c.left() < 4 {
        return Err(cut("the colour mode data", 26));
    }
    let (colour_data, _) =
        section(&mut c, false, "the colour mode data", &ParseOptions { allow_partial: false, ..*o }, w)?;
    if c.left() < 4 {
        return Err(cut("the image resources", c.pos));
    }
    let (res, res_cut) = section(&mut c, false, "the image resources", o, w)?;
    let resources = resources(bytes, res, o.strict, w)?;
    let mut file =
        File { header, colour_data, resources, layers: None, blocks: Vec::new(), image: None, layer_count: 0 };
    if res_cut {
        return Ok(file);
    }
    if c.left() < if psb { 8 } else { 4 } {
        let e = cut("the layer and mask information", c.pos);
        if !o.allow_partial {
            return Err(e);
        }
        w.push(e);
        return Ok(file);
    }
    let (lm, lm_cut) = section(&mut c, psb, "the layer and mask information", o, w)?;
    if o.layers && !lm.data.is_empty() {
        let (layers, blocks) = layer_section(bytes, lm, &header, o, w)?;
        file.layer_count = layers.as_ref().map_or(0, |l| {
            let n = l.records.len().min(i16::MAX as usize) as i16;
            if l.merged_alpha {
                -n
            } else {
                n
            }
        });
        file.layers = layers;
        file.blocks = blocks;
    } else if !lm.data.is_empty() {
        // the layer count and the global blocks still say whether the flattened image has transparency
        let (count, blocks) = global_blocks_only(bytes, lm, &header, o, w)?;
        file.layer_count = count;
        file.blocks = blocks;
    }
    if !lm_cut {
        if c.left() >= 2 {
            file.image = Some(Span { data: &bytes[c.pos..c.end], at: c.pos });
        } else {
            let e = cut("the image data", c.pos);
            if !o.allow_partial {
                return Err(e);
            }
            w.push(e);
        }
    }
    Ok(file)
}

fn resources<'a>(b: &'a [u8], s: Span<'a>, strict: bool, w: &mut Warnings) -> Result<Vec<Resource<'a>>, ImagingError> {
    let mut out = Vec::new();
    let mut c = Cur::new(b, s.at, s.at + s.data.len());
    while c.left() > 0 {
        let at = c.pos;
        if c.left() < 12 {
            soft(strict, w, ImagingError::format("bytes after the last image resource").at(at as u64))?;
            break;
        }
        let sig = c.take(4, "an image resource")?;
        if !matches!(sig, b"8BIM" | b"MeSa" | b"AgHg" | b"PHUT" | b"DCSR") {
            soft(
                strict,
                w,
                ImagingError::format("an image resource without its signature: the rest skipped").at(at as u64),
            )?;
            break;
        }
        let r = (|| {
            let id = c.u16("an image resource")?;
            let n = c.u8("an image resource")? as usize;
            c.skip(n + (n + 1) % 2, "an image resource's name")?;
            let size = c.u32("an image resource")? as usize;
            let dat = c.pos;
            let data = c.take(size, "an image resource")?;
            if size % 2 == 1 && c.left() > 0 {
                c.skip(1, "an image resource")?;
            }
            Ok::<_, ImagingError>(Resource { id, data: Span { data, at: dat } })
        })();
        match r {
            Ok(r) => out.push(r),
            Err(e) => {
                soft(strict, w, e)?;
                break;
            }
        }
    }
    Ok(out)
}

/// The tagged blocks from `c` to its end; `align` is the padding the writer may have added after each block.
fn blocks<'a>(c: &mut Cur<'a>, psb: bool, strict: bool, w: &mut Warnings) -> Result<Vec<Block<'a>>, ImagingError> {
    let mut out = Vec::new();
    while c.left() > 0 {
        if !c.at_signature() {
            // padding a writer left before the next block or the end
            let start = c.pos;
            let mut k = 0;
            while c.left() > 0 && !c.at_signature() && k < 3 {
                c.pos += 1;
                k += 1;
            }
            if c.left() == 0 {
                break;
            }
            if !c.at_signature() {
                c.pos = start;
                soft(strict, w, ImagingError::format("bytes that are not a tagged block: skipped").at(start as u64))?;
                c.pos = c.end;
                break;
            }
        }
        let at = c.pos;
        let r = (|| {
            c.skip(4, "a tagged block")?;
            let k = c.take(4, "a tagged block")?;
            let key = [k[0], k[1], k[2], k[3]];
            let len = c.len(psb && long_key(&key), "a tagged block")?;
            if len > c.left() as u64 {
                return Err(cut("a tagged block", at));
            }
            let dat = c.pos;
            let data = c.take(len as usize, "a tagged block")?;
            Ok::<_, ImagingError>(Block { key, data: Span { data, at: dat } })
        })();
        match r {
            Ok(b) => out.push(b),
            Err(e) => {
                soft(strict, w, e)?;
                c.pos = c.end;
                break;
            }
        }
    }
    Ok(out)
}

fn rect(c: &mut Cur<'_>, what: &str) -> Result<[i32; 4], ImagingError> {
    Ok([c.i32(what)?, c.i32(what)?, c.i32(what)?, c.i32(what)?])
}

fn mask_data(s: &[u8], at: usize, has_real: bool) -> Result<MaskData, ImagingError> {
    let mut c = Cur::new(s, 0, s.len());
    let fix = |e: ImagingError| ImagingError { offset: Some(at as u64), ..e };
    let what = "a layer's mask data";
    let mut m = MaskData { rect: rect(&mut c, what).map_err(fix)?, ..Default::default() };
    m.default = c.u8(what).map_err(fix)?;
    m.flags = c.u8(what).map_err(fix)?;
    if has_real && s.len() >= 36 {
        let f = c.u8(what).map_err(fix)?;
        let b = c.u8(what).map_err(fix)?;
        m.real = Some((f, b, rect(&mut c, what).map_err(fix)?));
    }
    if m.flags & 16 != 0 {
        let p = c.u8(what).map_err(fix)?;
        if p & 1 != 0 {
            m.density = Some(c.u8(what).map_err(fix)?);
        }
        if p & 2 != 0 {
            m.feather = Some(f64::from_bits(c.u64(what).map_err(fix)?));
        }
        if p & 4 != 0 {
            c.skip(1, what).map_err(fix)?;
        }
        if p & 8 != 0 {
            c.skip(8, what).map_err(fix)?;
        }
    }
    Ok(m)
}

/// The layer info: the count, the records and their channels' data (`s` is its body, without its length).
pub(crate) fn layer_info<'a>(
    b: &'a [u8],
    s: Span<'a>,
    h: &Header,
    o: &ParseOptions,
    w: &mut Warnings,
) -> Result<Layers<'a>, ImagingError> {
    let psb = h.psb();
    let mut c = Cur::new(b, s.at, s.at + s.data.len());
    if c.left() < 2 {
        return Ok(Layers::default());
    }
    let count = c.i16("the layer count")?;
    let n = count.unsigned_abs() as usize;
    if n > o.max_layers {
        return Err(ImagingError::limit("the file holds more layers than the limits allow").at(s.at as u64));
    }
    if n * 34 > c.left() {
        return Err(cut("the layer records", c.pos));
    }
    let mut records = Vec::with_capacity(n);
    let mut lens = Vec::with_capacity(n);
    for _ in 0..n {
        let at = c.pos;
        let what = "a layer record";
        let r = rect(&mut c, what)?;
        if r[2] < r[0] || r[3] < r[1] {
            return Err(
                ImagingError::format("a layer's bottom is above its top or its right before its left").at(at as u64)
            );
        }
        let nch = c.u16(what)? as usize;
        if nch > 64 {
            return Err(ImagingError::format(format!("a layer with {nch} channels")).at(at as u64 + 16));
        }
        let mut ch = Vec::with_capacity(nch);
        for _ in 0..nch {
            let id = c.i16(what)?;
            let len = c.len(psb, what)?;
            ch.push((id, len));
        }
        if c.take(4, what)? != b"8BIM" {
            return Err(ImagingError::format("a layer record without its blend mode signature").at(c.pos as u64 - 4));
        }
        let k = c.take(4, what)?;
        let blend = [k[0], k[1], k[2], k[3]];
        let opacity = c.u8(what)?;
        let clipping = c.u8(what)?;
        let flags = c.u8(what)?;
        c.skip(1, what)?;
        let extra_len = c.u32(what)? as usize;
        let ex_at = c.pos;
        if extra_len > c.left() {
            return Err(cut("a layer record's extra data", ex_at));
        }
        let mut e = Cur::new(b, ex_at, ex_at + extra_len);
        c.pos += extra_len;
        let mlen = e.u32(what)? as usize;
        let mat = e.pos;
        let mraw = e.take(mlen, "a layer's mask data")?;
        let has_real = ch.iter().any(|&(id, _)| id == -3);
        let mask = if mlen == 0 { None } else { Some(mask_data(mraw, mat, has_real)?) };
        let rlen = e.u32(what)? as usize;
        let ranges = e.take(rlen, "a layer's blending ranges")?;
        let nl = e.u8(what)? as usize;
        let name = e.take(nl, "a layer's name")?;
        let pad = (4 - (nl + 1) % 4) % 4;
        e.skip(pad.min(e.left()), "a layer's name")?;
        let blocks = blocks(&mut e, psb, o.strict, w)?;
        records.push(Record {
            at,
            rect: r,
            channels: Vec::new(),
            blend,
            opacity,
            clipping,
            flags,
            mask,
            ranges,
            name,
            blocks,
        });
        lens.push(ch);
    }
    // the channels' data, in record order
    for (rec, ch) in records.iter_mut().zip(lens) {
        for (id, len) in ch {
            let at = c.pos;
            let avail = c.left() as u64;
            if len > avail {
                let e = cut("a layer's channel data", at);
                if !o.allow_partial {
                    return Err(e);
                }
                if !w.iter().any(|x| x.message == e.message) {
                    w.push(e);
                }
                rec.channels.push(Channel { id, data: Span { data: &b[at..c.end], at } });
                c.pos = c.end;
                continue;
            }
            let data = c.take(len as usize, "a layer's channel data")?;
            rec.channels.push(Channel { id, data: Span { data, at } });
        }
    }
    // writers pad the layer info to 2 or 4 bytes
    let rest = &b[c.pos..c.end];
    if rest.len() > 3 || rest.iter().any(|&x| x != 0) {
        soft(o.strict, w, ImagingError::format("bytes after the layers' channel data").at(c.pos as u64))?;
    }
    Ok(Layers { records, merged_alpha: count < 0 })
}

type Section<'a> = (Option<Layers<'a>>, Vec<Block<'a>>);

/// The layer and mask section: the layer info (or, in 16- and 32-bit files, the `Lr16` / `Lr32` block holding
/// it), the global mask and the global blocks.
fn layer_section<'a>(
    b: &'a [u8],
    s: Span<'a>,
    h: &Header,
    o: &ParseOptions,
    w: &mut Warnings,
) -> Result<Section<'a>, ImagingError> {
    let psb = h.psb();
    let mut c = Cur::new(b, s.at, s.at + s.data.len());
    let (info, _) = section(&mut c, psb, "the layer info", o, w)?;
    let mut layers = if info.data.is_empty() { None } else { Some(layer_info(b, info, h, o, w)?) };
    let blocks = after_info(&mut c, psb, o, w)?;
    if layers.is_none() {
        if let Some(bl) = blocks.iter().find(|x| &x.key == b"Lr16" || &x.key == b"Lr32") {
            layers = Some(layer_info(b, bl.data, h, o, w)?);
        }
    }
    Ok((layers, blocks))
}

/// The global layer mask info (skipped) and the global tagged blocks.
fn after_info<'a>(
    c: &mut Cur<'a>,
    psb: bool,
    o: &ParseOptions,
    w: &mut Warnings,
) -> Result<Vec<Block<'a>>, ImagingError> {
    if c.left() >= 4 && !c.at_signature() {
        let len = c.u32("the global layer mask info")? as usize;
        if len > c.left() {
            soft(o.strict, w, cut("the global layer mask info", c.pos))?;
            return Ok(Vec::new());
        }
        c.pos += len;
    }
    blocks(c, psb, o.strict, w)
}

/// The layer count and the global blocks, the layer records left unread (the flattened image needs no more).
fn global_blocks_only<'a>(
    b: &'a [u8],
    s: Span<'a>,
    h: &Header,
    o: &ParseOptions,
    w: &mut Warnings,
) -> Result<(i16, Vec<Block<'a>>), ImagingError> {
    let psb = h.psb();
    let mut c = Cur::new(b, s.at, s.at + s.data.len());
    let count_at = |d: &[u8]| if d.len() >= 2 { i16::from_be_bytes([d[0], d[1]]) } else { 0 };
    let Ok(len) = c.len(psb, "the layer info") else { return Ok((0, Vec::new())) };
    if len > c.left() as u64 {
        return Ok((count_at(&b[c.pos..c.end]), Vec::new()));
    }
    let mut count = count_at(&b[c.pos..c.pos + len as usize]);
    c.pos += len as usize;
    let out = after_info(&mut c, psb, o, w).unwrap_or_default();
    if len == 0 {
        if let Some(bl) = out.iter().find(|x| &x.key == b"Lr16" || &x.key == b"Lr32") {
            count = count_at(bl.data.data);
        }
    }
    Ok((count, out))
}
