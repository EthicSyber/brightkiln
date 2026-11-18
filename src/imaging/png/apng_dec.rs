//! Reading animated PNG: the `acTL`, `fcTL` and `fdAT` chunks, inside the streaming decoder.
//!
//! Each frame after the default image is decoded with the default image's row decoder (the IHDR colour type, bit
//! depth and interlacing, the shared palette and transparency) from its `fdAT` data, as it arrives.

use super::{Bad, PngDecoder, Rows};
use crate::imaging::{AnimFrame, Blend, Delay, Dispose, ImagingError};

/// A frame control chunk (`fcTL`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ctl {
    /// The chunk's offset.
    pub at: u64,
    pub w: u32,
    pub h: u32,
    pub x: u32,
    pub y: u32,
    pub delay: Delay,
    pub dispose: Dispose,
    pub blend: Blend,
}

/// A frame being read.
struct Current {
    ctl: Ctl,
    /// The row decoder; `None` for a frame wholly outside the canvas (its data is skipped).
    rows: Option<Rows>,
    /// The frame's number (counting the default image when it is frame 0).
    index: usize,
}

/// What the decoder gathers of an animation.
#[derive(Default)]
pub(crate) struct Apng {
    /// `acTL`: the number of frames it gives, and the number of plays.
    pub actl: Option<(u32, u32)>,
    /// The next sequence number expected.
    seq: u32,
    /// The `fcTL` before the image data: the default image is frame 0.
    pub default_ctl: Option<Ctl>,
    cur: Option<Current>,
    /// The frames after the default image, in order.
    pub frames: Vec<AnimFrame>,
    /// The bytes the frames take, as stored.
    bytes: u64,
    /// Reading of frames stopped at damage (later frame chunks are ignored).
    pub stopped: bool,
    /// The default image's size in bytes, counted once the animation is known to include it.
    default_bytes: u64,
    /// The frames found after the default image (frames left out included).
    pub seen: u64,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

impl PngDecoder {
    /// A decoder that also reads the frames of an animated PNG (see [`super::super::decode_animated`]). The EXIF
    /// orientation is never applied (it stays in the metadata).
    pub(crate) fn new_animated(opts: &super::DecodeOptions) -> PngDecoder {
        let mut o = *opts;
        o.apply_orientation = false;
        let mut d = PngDecoder::new(&o);
        d.anim = Some(Box::default());
        d
    }

    /// A damaged frame: ends the animation there, with a warning.
    fn frame_damage(&mut self, msg: String, at: u64) {
        self.warnings.push(ImagingError::format(msg).at(at));
        if let Some(a) = self.anim.as_deref_mut() {
            a.stopped = true;
            a.cur = None;
        }
    }

    /// Checks a sequence number (a soft problem when it is not the one expected).
    fn apng_seq(&mut self, n: u32) -> Result<(), Bad> {
        let a = self.anim.as_deref_mut().expect("animated");
        let want = a.seq;
        a.seq = n.wrapping_add(1);
        if n != want {
            return Err(format!("APNG sequence number {n} where {want} was expected").into());
        }
        Ok(())
    }

    /// The `acTL` chunk of an animated read.
    pub(super) fn apng_actl(&mut self, body: &[u8]) -> Result<(), Bad> {
        if body.len() != 8 {
            return Err("chunk acTL has the wrong length".into());
        }
        let (n, plays) = (be32(body), be32(&body[4..]));
        if n == 0 {
            return Err("acTL says the animation has no frames (read as a still image)".into());
        }
        if let Some(hd) = self.header.as_mut() {
            hd.animated = true;
        }
        self.anim.as_deref_mut().expect("animated").actl = Some((n, plays));
        Ok(())
    }

    /// An `fcTL` or `fdAT` chunk of an animated read.
    pub(super) fn apng_chunk(&mut self, name: &[u8; 4], body: Vec<u8>) -> Result<(), Bad> {
        let Some(a) = self.anim.as_deref() else { return Ok(()) };
        if a.actl.is_none() || a.stopped {
            return Ok(());
        }
        if name == b"fcTL" {
            self.apng_fctl(&body)
        } else {
            self.apng_fdat(&body)
        }
    }

    fn apng_fctl(&mut self, body: &[u8]) -> Result<(), Bad> {
        let at = self.chunk_start;
        if body.len() != 26 {
            self.end_frame()?;
            self.frame_damage("chunk fcTL has the wrong length; the animation ends there".into(), at);
            return Ok(());
        }
        let seq = self.apng_seq(be32(body));
        let (w, h, x, y) = (be32(&body[4..]), be32(&body[8..]), be32(&body[12..]), be32(&body[16..]));
        let delay = Delay { num: be16(&body[20..]) as u32, den: be16(&body[22..]) as u32 };
        let mut soft: Vec<String> = Vec::new();
        let dispose = match body[24] {
            0 => Dispose::None,
            1 => Dispose::Background,
            2 => Dispose::Previous,
            v => {
                soft.push(format!("fcTL has an unknown dispose op {v} (read as none)"));
                Dispose::None
            }
        };
        let blend = match body[25] {
            0 => Blend::Source,
            1 => Blend::Over,
            v => {
                soft.push(format!("fcTL has an unknown blend op {v} (read as source)"));
                Blend::Source
            }
        };
        let ctl = Ctl { at, w, h, x, y, delay, dispose, blend };
        if let Err(b) = seq {
            self.report(b)?;
        }
        for m in soft {
            self.report(Bad::Soft(m))?;
        }
        let hd = self.header.expect("IHDR is first");
        if !self.idat_started {
            let bpp = self.out_bpp();
            let a = self.anim.as_deref_mut().expect("animated");
            if a.default_ctl.is_some() {
                return Err("more than one fcTL chunk before the image data (the later one is ignored)".into());
            }
            a.default_ctl = Some(Ctl { x: 0, y: 0, w: hd.width, h: hd.height, ..ctl });
            a.default_bytes = hd.width as u64 * hd.height as u64 * bpp as u64;
            if (x, y, w, h) != (0, 0, hd.width, hd.height) {
                return Err("the first fcTL chunk does not match the image's size (the image's is used)".into());
            }
            return Ok(());
        }
        self.end_frame()?;
        self.anim.as_deref_mut().expect("animated").seen += 1;
        if w == 0 || h == 0 {
            self.frame_damage("APNG frame has no pixels; the animation ends there".into(), at);
            return Ok(());
        }
        self.opts.limits.check(w as u64, h as u64).map_err(|e| Bad::Hard(e.at(at)))?;
        let bytes = w as u64 * h as u64 * self.out_bpp() as u64;
        let a = self.anim.as_deref().expect("animated");
        let counted = a.frames.len() + a.default_ctl.is_some() as usize;
        let total = a.bytes + a.default_bytes;
        self.opts.limits.check_frame(counted, total, bytes).map_err(|e| Bad::Hard(e.at(at)))?;
        let inside = x < hd.width && y < hd.height;
        if x as u64 + w as u64 > hd.width as u64 || y as u64 + h as u64 > hd.height as u64 {
            self.report(Bad::Soft("APNG frame reaches past the canvas; cut to fit".into()))?;
        }
        let rows = if inside { Some(self.make_rows(w, h).map_err(Bad::Hard)?) } else { None };
        let a = self.anim.as_deref_mut().expect("animated");
        a.bytes += if inside { bytes } else { 0 };
        a.cur = Some(Current { ctl, rows, index: counted });
        Ok(())
    }

    fn apng_fdat(&mut self, body: &[u8]) -> Result<(), Bad> {
        if body.len() < 4 {
            return Err("chunk fdAT is too short".into());
        }
        if self.anim.as_deref().is_some_and(|a| a.cur.is_none()) {
            return Err("fdAT chunk without a frame control chunk before it (ignored)".into());
        }
        if let Err(b) = self.apng_seq(be32(body)) {
            self.report(b)?;
        }
        let at = self.chunk_start;
        let a = self.anim.as_deref_mut().expect("animated");
        let Some(cur) = a.cur.as_mut() else { return Ok(()) };
        let index = cur.index;
        let Some(rows) = cur.rows.as_mut() else { return Ok(()) };
        match rows.feed(&body[4..]) {
            Ok(false) => Ok(()),
            Ok(true) => Err(format!("too much image data in APNG frame {index}").into()),
            Err((msg, _)) => {
                self.frame_damage(format!("APNG frame {index}: {msg}; the animation ends there"), at);
                Ok(())
            }
        }
    }

    /// Reports a chunk problem found inside a handler that goes on afterwards.
    fn report(&mut self, b: Bad) -> Result<(), Bad> {
        match b {
            Bad::Hard(e) => Err(Bad::Hard(e)),
            Bad::Soft(m) => {
                let at = self.chunk_start;
                self.soft(m, at).map_err(Bad::Hard)
            }
        }
    }

    /// Bytes per pixel of the frames' format.
    fn out_bpp(&self) -> usize {
        let h = self.header.expect("IHDR is first");
        let expand = self.opts.expand_palette;
        let ch = match h.color_type {
            super::ColorType::Grey if self.key.is_some() => 2,
            super::ColorType::Rgb if self.key.is_some() => 4,
            super::ColorType::Indexed if expand => 4,
            super::ColorType::Indexed => 1,
            ct => ct.channels(),
        };
        ch * if h.bit_depth == 16 { 2 } else { 1 }
    }

    /// Finishes the frame being read, if any: keeps it when its data is complete.
    pub(super) fn end_frame(&mut self) -> Result<(), Bad> {
        let Some(a) = self.anim.as_deref_mut() else { return Ok(()) };
        let Some(cur) = a.cur.take() else { return Ok(()) };
        let Some(rows) = cur.rows else { return Ok(()) };
        let (index, ctl) = (cur.index, cur.ctl);
        if !rows.done {
            let msg = format!("APNG frame {index} ends early");
            if !self.opts.allow_partial {
                self.frame_damage(format!("{msg}; the animation ends there"), ctl.at);
                return Ok(());
            }
            self.warnings.push(ImagingError::format(format!("{msg}; the missing rows are zero")).at(ctl.at));
        } else if !rows.z_done && !rows.z.is_done() && !rows.skip {
            self.soft(format!("the image data stream of APNG frame {index} does not end properly"), ctl.at)
                .map_err(Bad::Hard)?;
        }
        let hd = self.header.expect("IHDR is first");
        let mut raster = rows.raster;
        let (cw, ch) = (hd.width - ctl.x, hd.height - ctl.y);
        if ctl.w > cw || ctl.h > ch {
            let r = crate::Rect { x: 0, y: 0, w: ctl.w.min(cw) as i32, h: ctl.h.min(ch) as i32 };
            raster = raster.crop(r).map_err(|e| Bad::Hard(e.at(ctl.at)))?;
        }
        let a = self.anim.as_deref_mut().expect("animated");
        a.frames.push(AnimFrame {
            raster,
            x: ctl.x,
            y: ctl.y,
            delay: ctl.delay,
            dispose: ctl.dispose,
            blend: ctl.blend,
        });
        Ok(())
    }
}
