//! Layer transforms (`imaging::doc`, 0.34 2d2): moves, free transforms (scale, rotation, skew, perspective) and
//! flips and turns of layers, the selection's contents moved and transformed, and the selection itself, checked
//! against whole-canvas references of their documented rules on random documents (both depths, every kind of
//! layer, masks, with and without a selection), in random sessions undone and redone with every changed tile
//! marked, recorded as hashed scripts played on several thread counts, and with hostile values.

#[path = "support/doc_fix.rs"]
mod doc_fix;
#[path = "support/icc_ref.rs"]
mod icc_ref;
#[path = "support/lin_ref.rs"]
mod lin_ref;
use lin_ref::LinRef;

use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::composite::{composite, Composite};
use brightkiln::imaging::doc::{
    Combine, Command, Content, Document, History, HistoryLimits, Layer, LayerId, LayerMask, Parts, PlayOptions,
    Renderer, Resampling, Script, SelectOp, TextLayer,
};
use brightkiln::imaging::filter::{FilterOptions, Light};
use brightkiln::imaging::resample::{project, Affine, Frame, Projective, Sampler, Transform};
use brightkiln::imaging::{Depth, Edge, Orientation, PixelFormat, Raster};
use brightkiln::Rect;
use doc_fix::{command, layer_transform, parts, projective, random_doc, Lcg, ORIENTS, SAMPLERS};

const TILE: i64 = 256;

/// A random document: a soft selection on odd seeds, a hard one on seeds that are 2 mod 4.
fn doc(seed: u64, w: u32, h: u32) -> Document {
    let depth = if seed % 4 >= 2 { Depth::U16 } else { Depth::U8 };
    let mut d = random_doc(seed, w, h, depth, 5);
    let (fw, fh) = (w as f32, h as f32);
    if seed % 2 == 1 {
        let op = SelectOp::Ellipse { x: fw * 0.2, y: fh * 0.1, w: fw * 0.5, h: fh * 0.7, antialias: true };
        d.select(op, Combine::Replace).unwrap();
        let op = SelectOp::Rect { x: 1.5, y: 2.0, w: fw * 0.3, h: 3.25, antialias: true };
        d.select(op, Combine::Add).unwrap();
    } else if seed % 4 == 2 {
        let op = SelectOp::Rect { x: 3.0, y: 4.0, w: (fw * 0.4).floor(), h: (fh * 0.5).floor(), antialias: false };
        d.select(op, Combine::Replace).unwrap();
    }
    d
}

fn opts(sampler: Sampler, edge: Edge, frame: Frame) -> Transform {
    Transform { sampler, frame, base: FilterOptions { edge, light: Light::Stored, threads: 1, ..Default::default() } }
}

type Placed = (Raster, i32, i32);

/// What a raster is: pixels (`None`) or a mask (revealing outside or not).
type Of = Option<bool>;

/// A change of one raster: from it, its place and kind to its new self and place.
type RasterFn<'a> = dyn FnMut(&Raster, i32, i32, Of) -> Result<Placed, String> + 'a;

/// The rasters of `l` that `parts` name (a pixel layer's pixels, a group's layers with their masks, the layer's
/// own mask), changed by `f`.
fn walk(l: &Layer, parts: Parts, f: &mut RasterFn<'_>) -> Result<Layer, String> {
    let mut l = l.clone();
    if parts != Parts::Mask {
        match &mut l.content {
            Content::Pixels { raster, x, y } => (*raster, *x, *y) = f(raster, *x, *y, None)?,
            Content::Group { children, .. } => {
                for c in children.iter_mut() {
                    *c = walk(c, Parts::Both, f)?;
                }
            }
            _ => {}
        }
    }
    if parts != Parts::Content {
        if let Some(m) = &mut l.mask {
            (m.raster, m.x, m.y) = f(&m.raster, m.x, m.y, Some(m.reveal_outside))?;
        }
    }
    Ok(l)
}

/// The text layers of `l` that `parts` name (text is drawn again from its placement, not resampled), each
/// changed by `f`.
fn texts(l: &mut Layer, parts: Parts, f: &mut dyn FnMut(&mut TextLayer)) {
    if parts == Parts::Mask {
        return;
    }
    match &mut l.content {
        Content::Text(t) => f(t),
        Content::Group { children, .. } => children.iter_mut().for_each(|c| texts(c, Parts::Both, f)),
        _ => {}
    }
}

/// Text layers' placements followed by `m`.
fn map_texts(l: &mut Layer, parts: Parts, m: &Affine) {
    texts(l, parts, &mut |t| t.placement = t.placement.then(m));
}

/// Why a layer transform of `parts` of `l` must fail, if it must: locked (it or a layer in it), or naming a part
/// it lacks.
fn refused(l: &Layer, parts: Parts) -> bool {
    fn any_locked(l: &Layer) -> bool {
        l.locked || l.children().iter().any(any_locked)
    }
    let adj = matches!(l.content, Content::Adjustment(_));
    any_locked(l)
        || (parts == Parts::Content && adj)
        || (parts == Parts::Mask && l.mask.is_none())
        || (parts == Parts::Both && adj && l.mask.is_none())
}

/// A raster at `(x, y)` mapped through `m` into its fitted bounds (the documented rule), an empty one staying at
/// the origin.
/// In linear light (`lin`) pixels (not masks) are decoded, mapped and encoded, except with the nearest sampler.
fn mapped(
    r: &Raster,
    x: i32,
    y: i32,
    m: &Projective,
    sampler: Sampler,
    of: Of,
    lin: Option<&LinRef>,
) -> Result<Placed, String> {
    if r.width() == 0 || r.height() == 0 {
        return Ok((r.clone(), 0, 0));
    }
    let local = Projective::from(Affine::translate(x as f64, y as f64)).then(m);
    let b = local.bounds(r.width(), r.height()).ok_or("behind the horizon or too large")?;
    let edge = if of == Some(true) { Edge::Constant([1.0; 4]) } else { Edge::Transparent };
    let o = opts(sampler, edge, Frame::Rect(b));
    let out = match lin {
        Some(l) if of.is_none() && sampler != Sampler::Nearest => {
            l.encode(&project(&l.decode(r), &local, &o).map_err(|e| e.message)?, r.format().depth)
        }
        _ => project(r, &local, &o).map_err(|e| e.message)?,
    };
    Ok((out, b.x, b.y))
}

/// The curves of a document drawn in linear light.
fn linref(d: &Document) -> Option<LinRef> {
    d.linear_light().then(|| LinRef::new(&d.profile().unwrap()))
}

/// A test document, drawn in linear light with a random profile when `linear`.
fn doc_in(seed: u64, w: u32, h: u32, linear: bool) -> Document {
    let mut d = doc(seed, w, h);
    if linear {
        let mut prng = icc_ref::Rng(seed + 101);
        d.assign_profile(Some(&lin_ref::random_profile(&mut prng))).unwrap();
        d.set_linear_light(true);
    }
    d
}

/// Seeds on stored values, then a few in linear light (0.34 4a3).
fn cases(stored: u64, linear: u64) -> impl Iterator<Item = (u64, bool)> {
    (0..stored).map(|s| (s, false)).chain((0..linear).map(|s| (s + 500, true)))
}

/// The document with layer `id` replaced by `l`.
fn with(d: &Document, id: LayerId, l: Layer) -> Document {
    let mut e = d.clone();
    e.edit(id, |x| *x = l).unwrap();
    e
}

/// A map that is a whole-pixel move, and the move.
fn whole_move(m: &Projective) -> Option<(i32, i32)> {
    let a = m.to_affine()?;
    let whole = |v: f64| v == v.floor() && v.abs() < 1e9;
    let moves = a.a == 1.0 && a.b == 0.0 && a.d == 0.0 && a.e == 1.0 && whole(a.c) && whole(a.f);
    moves.then_some((a.c as i32, a.f as i32))
}

fn ref_translate(d: &Document, id: LayerId, dx: i32, dy: i32, parts: Parts) -> Result<Document, String> {
    let l = d.layer(id).ok_or("no layer")?;
    if refused(l, parts) {
        return Err("refused".into());
    }
    let mv = |v: i32, by: i32| i32::try_from(v as i64 + by as i64).map_err(|_| "past the range".to_string());
    let mut l = walk(l, parts, &mut |r, x, y, _| Ok((r.clone(), mv(x, dx)?, mv(y, dy)?)))?;
    map_texts(&mut l, parts, &Affine::translate(dx as f64, dy as f64));
    Ok(with(d, id, l))
}

fn ref_transform(d: &Document, id: LayerId, m: &Projective, s: Sampler, parts: Parts) -> Result<Document, String> {
    let l = d.layer(id).ok_or("no layer")?;
    if refused(l, parts)
        || !m.a.is_finite()
        || m.inverse().is_none()
        || ![m.b, m.c, m.d, m.e, m.f, m.g, m.h, m.i].iter().all(|v| v.is_finite())
    {
        return Err("refused".into());
    }
    let mut has_text = false;
    texts(&mut l.clone(), parts, &mut |_| has_text = true);
    if has_text && m.to_affine().is_none() {
        return Err("refused: a perspective of text".into());
    }
    if let Some((dx, dy)) = whole_move(m) {
        return ref_translate(d, id, dx, dy, parts);
    }
    let lin = linref(d);
    let mut l = walk(l, parts, &mut |r, x, y, of| mapped(r, x, y, m, s, of, lin.as_ref()))?;
    if let Some(a) = m.to_affine() {
        map_texts(&mut l, parts, &a);
    }
    Ok(with(d, id, l))
}

/// The box of what a raster shows: alpha above 0 for pixels, values unlike the outside value for masks.
fn shown(r: &Raster, x: i32, y: i32, of: Of) -> Option<Rect> {
    let b = r.to_bytes();
    let bpp = r.format().bytes_per_pixel();
    let wide = r.format().depth == Depth::U16;
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for j in 0..r.height() as usize {
        for i in 0..r.width() as usize {
            let p = &b[(j * r.width() as usize + i) * bpp..][..bpp];
            let last = if wide { u16::from_ne_bytes([p[bpp - 2], p[bpp - 1]]) as u32 } else { p[bpp - 1] as u32 };
            let top = if wide { 65535 } else { 255 };
            let shows = match of {
                None => last > 0,
                Some(false) => last > 0,
                Some(true) => last < top,
            };
            if shows {
                (x0, x1, y0, y1) = (x0.min(i as i64), x1.max(i as i64 + 1), y0.min(j as i64), y1.max(j as i64 + 1));
            }
        }
    }
    (x1 > x0).then(|| Rect { x: x0 as i32 + x, y: y0 as i32 + y, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
}

/// The map turning a `w` x `h` box as `o` turns an image, the turned box at the origin.
fn orient_map(o: Orientation, w: f64, h: f64) -> Affine {
    let m = |a, b, c, d, e, f| Affine { a, b, c, d, e, f };
    match o {
        Orientation::Normal => Affine::IDENTITY,
        Orientation::MirrorHorizontal => m(-1.0, 0.0, w, 0.0, 1.0, 0.0),
        Orientation::Rotate180 => m(-1.0, 0.0, w, 0.0, -1.0, h),
        Orientation::MirrorVertical => m(1.0, 0.0, 0.0, 0.0, -1.0, h),
        Orientation::Transpose => m(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
        Orientation::Rotate90 => m(0.0, -1.0, h, 1.0, 0.0, 0.0),
        Orientation::Transverse => m(0.0, -1.0, h, -1.0, 0.0, w),
        _ => m(0.0, 1.0, 0.0, -1.0, 0.0, w),
    }
}

fn ref_orient(d: &Document, id: LayerId, o: Orientation, parts: Parts) -> Result<Document, String> {
    let l = d.layer(id).ok_or("no layer")?;
    if refused(l, parts) {
        return Err("refused".into());
    }
    let mut u: Option<Rect> = None;
    walk(l, parts, &mut |r, x, y, of| {
        if let Some(b) = shown(r, x, y, of) {
            u = Some(match u {
                None => b,
                Some(a) => {
                    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
                    let x1 = (a.x + a.w).max(b.x + b.w);
                    let y1 = (a.y + a.h).max(b.y + b.h);
                    Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
                }
            });
        }
        Ok((r.clone(), x, y))
    })?;
    texts(&mut l.clone(), parts, &mut |t| {
        if let Some(b) = t.drawn().and_then(|(r, x, y)| shown(r, x, y, None)) {
            u = Some(match u {
                None => b,
                Some(a) => {
                    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
                    let x1 = (a.x + a.w).max(b.x + b.w);
                    let y1 = (a.y + a.h).max(b.y + b.h);
                    Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
                }
            });
        }
    });
    let Some(u) = u else { return Ok(d.clone()) };
    if o == Orientation::Normal {
        return Ok(d.clone());
    }
    let (w2, h2) = if o.swaps_size() { (u.h, u.w) } else { (u.w, u.h) };
    let cx = u.x as i64 + (u.w as i64 - w2 as i64).div_euclid(2);
    let cy = u.y as i64 + (u.h as i64 - h2 as i64).div_euclid(2);
    let turn = orient_map(o, u.w as f64, u.h as f64);
    let l = walk(l, parts, &mut |r, x, y, _| {
        let (rx, ry) = ((x - u.x) as f64, (y - u.y) as f64);
        let (rw, rh) = (r.width() as f64, r.height() as f64);
        let pts = [(rx, ry), (rx + rw, ry), (rx, ry + rh), (rx + rw, ry + rh)].map(|(a, b)| turn.apply(a, b));
        let nx = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) as i64 + cx;
        let ny = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) as i64 + cy;
        Ok((r.orient(o).unwrap(), nx as i32, ny as i32))
    })?;
    let mut l = l;
    let tm = Affine::translate(-(u.x as f64), -(u.y as f64)).then(&turn).then(&Affine::translate(cx as f64, cy as f64));
    map_texts(&mut l, parts, &tm);
    Ok(with(d, id, l))
}

/// Codes of a raster's bytes.
fn codes(r: &Raster) -> Vec<u32> {
    let b = r.to_bytes();
    if r.format().depth == Depth::U16 {
        b.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as u32).collect()
    } else {
        b.iter().map(|&c| c as u32).collect()
    }
}

fn from_codes(w: u32, h: u32, fmt: PixelFormat, v: &[u32]) -> Raster {
    let b: Vec<u8> = if fmt.depth == Depth::U16 {
        v.iter().flat_map(|&c| (c as u16).to_ne_bytes()).collect()
    } else {
        v.iter().map(|&c| c as u8).collect()
    };
    Raster::from_bytes(w, h, fmt, &b).unwrap()
}

/// Round half up of `a·b / m`.
fn mul(a: u32, b: u32, m: u32) -> u32 {
    ((2 * a as u64 * b as u64 + m as u64) / (2 * m as u64)) as u32
}

/// The `w` x `h` part of a raster at `(x, y)` taken at canvas `(ax, ay)`, `fill` outside it.
fn part(r: &Raster, x: i32, y: i32, a: Rect, fill: &[u32]) -> Vec<u32> {
    let c = codes(r);
    let n = fill.len();
    let mut out = Vec::new();
    for j in 0..a.h {
        for i in 0..a.w {
            let (px, py) = (a.x + i - x, a.y + j - y);
            if px >= 0 && py >= 0 && (px as u32) < r.width() && (py as u32) < r.height() {
                let k = (py as usize * r.width() as usize + px as usize) * n;
                out.extend_from_slice(&c[k..k + n]);
            } else {
                out.extend_from_slice(fill);
            }
        }
    }
    out
}

/// The rule of moving or transforming the selection's contents, from public calls: the target, the canvas
/// rectangles that changed (not checked: the marks are) and the new selection.
fn ref_lifted(
    d: &Document,
    id: LayerId,
    mask: bool,
    m: &Projective,
    s: Sampler,
) -> Result<Option<(Placed, Raster)>, String> {
    let l = d.layer(id).ok_or("no layer")?;
    if l.locked {
        return Err("locked".into());
    }
    let (t, tx, ty, of) = if mask {
        let k = l.mask.as_ref().ok_or("no mask")?;
        (k.raster.clone(), k.x, k.y, Some(k.reveal_outside))
    } else {
        match &l.content {
            Content::Pixels { raster, x, y } => (raster.clone(), *x, *y, None),
            _ => return Err("no pixels".into()),
        }
    };
    let sel = d.selection().ok_or("nothing selected")?;
    let sb = d.selection_bounds().ok_or("nothing selected")?;
    if m.to_affine() == Some(Affine::IDENTITY) {
        return Ok(None);
    }
    let fmt = t.format();
    let top = if fmt.depth == Depth::U16 { 65535 } else { 255 };
    let o = if of == Some(true) { top } else { 0 };
    let fill: Vec<u32> = if mask { vec![o] } else { vec![0; 4] };
    let tv = part(&t, tx, ty, sb, &fill);
    let sv = part(sel, 0, 0, sb, &[0]);
    let (mut lift, mut rest) = (Vec::new(), tv.clone());
    for (k, &sk) in sv.iter().enumerate() {
        if mask {
            lift.extend_from_slice(&[tv[k], sk]);
            rest[k] = ((2 * (tv[k] as u64 * (top - sk) as u64 + o as u64 * sk as u64) + top as u64) / (2 * top as u64))
                as u32;
        } else {
            let a = tv[k * 4 + 3];
            lift.extend_from_slice(&[tv[k * 4], tv[k * 4 + 1], tv[k * 4 + 2], mul(a, sk, top)]);
            rest[k * 4 + 3] = mul(a, top - sk, top);
        }
    }
    let lift_fmt = if mask { PixelFormat { mode: brightkiln::imaging::Mode::GreyAlpha, ..fmt } } else { fmt };
    let lift = from_codes(sb.w as u32, sb.h as u32, lift_fmt, &lift);
    let lin = if mask { None } else { linref(d) };
    let (lt, lx, ly) = mapped(&lift, sb.x, sb.y, m, s, None, lin.as_ref())?;
    // the target grown by whole tiles of its own grid to hold the mapped part
    let (rw, rh) = (t.width() as i64, t.height() as i64);
    let (rx, ry) = (tx as i64, ty as i64);
    let down = |a: i64, v: i64| a + (v - a).div_euclid(TILE) * TILE;
    let up = |a: i64, v: i64| a + (v - a + TILE - 1).div_euclid(TILE) * TILE;
    let n = (lx as i64, ly as i64, lx as i64 + lt.width() as i64, ly as i64 + lt.height() as i64);
    let inside = rw > 0 && rh > 0 && n.0 >= rx && n.1 >= ry && n.2 <= rx + rw && n.3 <= ry + rh;
    let (x0, y0, x1, y1) = if inside {
        (rx, ry, rx + rw, ry + rh)
    } else if rw == 0 || rh == 0 {
        (down(rx, n.0), down(ry, n.1), up(rx, n.2), up(ry, n.3))
    } else {
        (rx.min(down(rx, n.0)), ry.min(down(ry, n.1)), (rx + rw).max(up(rx, n.2)), (ry + rh).max(up(ry, n.3)))
    };
    let g = Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 };
    let mut gv = part(&t, tx, ty, g, &fill);
    // the remainder where the target was
    let nc = fill.len();
    for j in 0..sb.h {
        for i in 0..sb.w {
            let (cx, cy) = (sb.x + i, sb.y + j);
            let inside = cx >= tx && cy >= ty && ((cx - tx) as i64) < rw && ((cy - ty) as i64) < rh;
            if inside {
                let k = ((cy - g.y) as usize * g.w as usize + (cx - g.x) as usize) * nc;
                let q = (j as usize * sb.w as usize + i as usize) * nc;
                gv[k..k + nc].copy_from_slice(&rest[q..q + nc]);
            }
        }
    }
    let grown = from_codes(g.w as u32, g.h as u32, fmt, &gv);
    let c = Composite {
        x: lx - g.x,
        y: ly - g.y,
        base: AdjustOptions { threads: 1, ..Default::default() },
        ..Default::default()
    };
    let out = match &lin {
        Some(l) => l.composite_keeping(&grown, &lt, &c),
        None => composite(&grown, &lt, &c).unwrap(),
    };
    let ss = if s == Sampler::Nearest { Sampler::Nearest } else { Sampler::Bilinear };
    let local = Projective::from(Affine::translate(sb.x as f64, sb.y as f64)).then(m);
    if local.bounds(sb.w as u32, sb.h as u32).is_none() {
        return Err("behind the horizon".into());
    }
    let canvas = Rect { x: 0, y: 0, w: d.width() as i32, h: d.height() as i32 };
    let new_sel = project(&sel.crop(sb).unwrap(), &local, &opts(ss, Edge::Transparent, Frame::Rect(canvas))).unwrap();
    Ok(Some(((out, g.x, g.y), new_sel)))
}

/// The pixels (or mask) of a layer and their place.
fn target_of(d: &Document, id: LayerId, mask: bool) -> Placed {
    let l = d.layer(id).unwrap();
    if mask {
        let m = l.mask.as_ref().unwrap();
        return (m.raster.clone(), m.x, m.y);
    }
    let Content::Pixels { raster, x, y } = &l.content else { panic!("no pixels") };
    (raster.clone(), *x, *y)
}

fn flat(d: &Document) -> Raster {
    d.flatten(&Default::default()).unwrap()
}

#[test]
fn layer_transforms_follow_their_rules() {
    let mut checked = [0usize; 3];
    for (seed, linear) in cases(24, 10) {
        let d = doc_in(seed, 56, 40, linear);
        let mut rng = Lcg(seed * 7 + 1);
        for id in d.ids() {
            let p = parts(&mut rng);
            let (dx, dy) = (rng.below(41) as i32 - 20, rng.below(41) as i32 - 20);
            let what = format!("seed {seed}, layer {}", id.get());
            // move
            let mut e = d.clone();
            match (e.translate(id, dx, dy, p), ref_translate(&d, id, dx, dy, p)) {
                (Ok(()), Ok(want)) => {
                    assert!(e == want, "{what}: move {dx}, {dy} {p:?}");
                    checked[0] += 1;
                }
                (Err(_), Err(_)) => assert!(e == d, "{what}: a failing move changed the document"),
                (got, want) => panic!("{what}: move {p:?}: {got:?} vs {:?}", want.err()),
            }
            // free transform
            let m = projective(&mut rng, 56, 40);
            let s = SAMPLERS[rng.below(6) as usize];
            let mut e = d.clone();
            match (e.transform(id, &m, &Resampling::with(s), p), ref_transform(&d, id, &m, s, p)) {
                (Ok(()), Ok(want)) => {
                    assert!(e == want, "{what}: transform {m:?} {s:?} {p:?}");
                    checked[1] += 1;
                }
                (Err(_), Err(_)) => assert!(e == d, "{what}: a failing transform changed the document"),
                (got, want) => panic!("{what}: transform {m:?} {p:?}: {got:?} vs {:?}", want.err()),
            }
            // flips and turns
            let o = ORIENTS[rng.below(8) as usize];
            let mut e = d.clone();
            match (e.orient_layer(id, o, p), ref_orient(&d, id, o, p)) {
                (Ok(()), Ok(want)) => {
                    assert!(e == want, "{what}: {o:?} {p:?}");
                    checked[2] += 1;
                }
                (Err(_), Err(_)) => assert!(e == d, "{what}: a failing turn changed the document"),
                (got, want) => panic!("{what}: {o:?} {p:?}: {got:?} vs {:?}", want.err()),
            }
            assert!(e.selection() == d.selection(), "{what}: a layer transform left the selection alone");
        }
    }
    assert!(checked.iter().all(|&n| n > 60), "{checked:?}");
}

#[test]
fn selection_contents_follow_their_rule() {
    let mut checked = 0;
    for (seed, linear) in cases(24, 10) {
        let mut d = doc_in(seed, 48, 36, linear);
        if d.selection().is_none() {
            let op = SelectOp::Polygon {
                points: vec![[4.0, 3.0], [30.0, 6.5], [20.0, 30.0]],
                antialias: seed.is_multiple_of(3),
            };
            d.select(op, Combine::Replace).unwrap();
        }
        let mut rng = Lcg(seed * 11 + 5);
        let px: Vec<LayerId> =
            d.ids().into_iter().filter(|&i| matches!(d.layer(i).unwrap().content, Content::Pixels { .. })).collect();
        let masked: Vec<LayerId> = d.ids().into_iter().filter(|&i| d.layer(i).unwrap().mask.is_some()).collect();
        let targets: Vec<(LayerId, bool)> =
            px.iter().map(|&i| (i, false)).chain(masked.iter().map(|&i| (i, true))).collect();
        for (id, mask) in targets {
            for k in 0..2 {
                let m = if k == 0 {
                    Projective::from(Affine::translate(rng.below(21) as f64 - 10.0, rng.below(21) as f64 - 10.0))
                } else {
                    projective(&mut rng, 48, 36)
                };
                let s = SAMPLERS[rng.below(6) as usize];
                let what =
                    format!("seed {seed}, layer {} {}, {m:?} {s:?}", id.get(), if mask { "mask" } else { "pixels" });
                let mut e = d.clone();
                let got = e.transform_selected(id, mask, &m, &Resampling::with(s));
                match (got, ref_lifted(&d, id, mask, &m, s)) {
                    (Ok(()), Ok(Some((want, sel)))) => {
                        let t = target_of(&e, id, mask);
                        assert_eq!(
                            (t.1, t.2, t.0.width(), t.0.height()),
                            (want.1, want.2, want.0.width(), want.0.height()),
                            "{what}: place"
                        );
                        assert!(t.0 == want.0, "{what}: pixels");
                        assert!(e.selection() == Some(&sel), "{what}: selection");
                        checked += 1;
                    }
                    (Ok(()), Ok(None)) => assert!(e == d, "{what}: nothing to change"),
                    (Err(_), Err(_)) => assert!(e == d, "{what}: a failing transform changed the document"),
                    (got, want) => panic!("{what}: {got:?} vs {:?}", want.map(|_| ())),
                }
            }
        }
    }
    assert!(checked > 100, "{checked}");
}

#[test]
fn a_hard_selection_moved_by_whole_pixels_moves_bytes() {
    let mut d = Document::new(20, 10, Depth::U8).unwrap();
    let mut r = Raster::new(20, 10, doc_fix::fmt_of(Depth::U8)).unwrap();
    for y in 0..10 {
        for x in 0..20 {
            assert!(r.set_pixel(x, y, [x as f32 / 20.0, y as f32 / 10.0, 0.5, 1.0]));
        }
    }
    let id = d.push(Layer::pixels("p", r.clone())).unwrap();
    d.select(SelectOp::Rect { x: 2.0, y: 1.0, w: 4.0, h: 3.0, antialias: false }, Combine::Replace).unwrap();
    d.move_selected(id, false, 7, 5).unwrap();
    let (t, x, y) = target_of(&d, id, false);
    assert_eq!((x, y, t.width(), t.height()), (0, 0, 20, 10));
    for (cx, cy) in [(9, 6), (12, 8), (10, 7)] {
        assert_eq!(t.get_pixel(cx, cy), r.get_pixel(cx - 7, cy - 5), "({cx}, {cy}) moved");
    }
    assert_eq!(t.get_pixel(3, 2).unwrap()[3], 0.0, "the vacated part is transparent");
    assert_eq!(t.get_pixel(15, 2), r.get_pixel(15, 2), "the rest stays");
    assert_eq!(d.selection_bounds(), Some(Rect { x: 9, y: 6, w: 4, h: 3 }));
    // a mask's vacated part takes its outside value
    let mut m = Raster::new(20, 10, d.mask_format()).unwrap();
    m.fill([0.25, 0.25, 0.25, 1.0]);
    d.edit(id, |l| l.mask = Some(LayerMask { reveal_outside: true, ..LayerMask::new(m, 0, 0) })).unwrap();
    d.move_selected(id, true, -9, -6).unwrap();
    let (k, _, _) = target_of(&d, id, true);
    assert_eq!(k.get_pixel(10, 7).unwrap()[0], 1.0);
    assert_eq!(k.get_pixel(1, 1).unwrap()[0], 64.0 / 255.0);
}

#[test]
fn flips_and_turns_pivot_on_what_shows_rounded_down() {
    // a 3 x 2 drawing at (10, 4) in a raster grown to 256 x 256 at (-100, -100)
    let mut d = Document::new(40, 30, Depth::U8).unwrap();
    let mut r = Raster::new(256, 256, doc_fix::fmt_of(Depth::U8)).unwrap();
    for (i, (x, y)) in [(110, 104), (111, 104), (112, 104), (110, 105)].iter().enumerate() {
        assert!(r.set_pixel(*x, *y, [i as f32 / 4.0, 0.0, 0.0, 1.0]));
    }
    let id = d.push(Layer::pixels_at("p", r, -100, -100)).unwrap();
    assert_eq!(d.content_bounds(id, Parts::Both).unwrap(), Some(Rect { x: 10, y: 4, w: 3, h: 2 }));
    let start = d.clone();
    d.orient_layer(id, Orientation::Rotate90, Parts::Both).unwrap();
    // the turned box is 2 x 3 at (10 + floor(1 / 2), 4 + floor(-1 / 2)) = (10, 3)
    assert_eq!(d.content_bounds(id, Parts::Both).unwrap(), Some(Rect { x: 10, y: 3, w: 2, h: 3 }));
    let (t, _, _) = target_of(&d, id, false);
    assert_eq!(t.width(), 256);
    d.orient_layer(id, Orientation::Rotate270, Parts::Both).unwrap();
    // turning back lands one pixel away when the sides differ by an odd number (both round down) ...
    assert_eq!(d.content_bounds(id, Parts::Both).unwrap(), Some(Rect { x: 9, y: 3, w: 3, h: 2 }));
    // ... while undoing a turn is exact
    let mut h = History::new(start.clone(), Default::default());
    h.orient_layer(id, Orientation::Rotate90, Parts::Both).unwrap();
    h.undo().unwrap();
    assert!(*h.document() == start);
    // mirrors keep the box
    let mut e = start.clone();
    e.orient_layer(id, Orientation::MirrorHorizontal, Parts::Both).unwrap();
    assert_eq!(e.content_bounds(id, Parts::Both).unwrap(), Some(Rect { x: 10, y: 4, w: 3, h: 2 }));
    e.orient_layer(id, Orientation::MirrorHorizontal, Parts::Both).unwrap();
    assert!(e == start);
    // a layer showing nothing does not change
    let mut e = Document::new(10, 10, Depth::U8).unwrap();
    let id = e.push(Layer::pixels("clear", Raster::new(5, 5, doc_fix::fmt_of(Depth::U8)).unwrap())).unwrap();
    let before = e.clone();
    e.orient_layer(id, Orientation::Rotate90, Parts::Both).unwrap();
    assert!(e == before);
    let mut h = History::new(e, Default::default());
    h.orient_layer(id, Orientation::Rotate90, Parts::Both).unwrap();
    assert_eq!(h.undo_count(), 0);
}

#[test]
fn steps_are_named_and_moves_keep_no_pixels() {
    let d = doc(2, 120, 90);
    let px: Vec<LayerId> = d
        .ids()
        .into_iter()
        .filter(|&i| matches!(d.layer(i).unwrap().content, Content::Pixels { .. }) && !d.layer(i).unwrap().locked)
        .collect();
    let id = px[0];
    let mut h = History::new(d.clone(), Default::default());
    h.translate(id, 5, -3, Parts::Both).unwrap();
    h.transform(id, &Projective::from(Affine::translate(-5.0, 3.0)), &Resampling::default(), Parts::Content).unwrap();
    h.orient_layer(id, Orientation::Rotate180, Parts::Both).unwrap();
    h.transform(id, &Projective::from(Affine::rotate_about(10.0, 60.0, 45.0)), &Resampling::default(), Parts::Both)
        .unwrap();
    let q = Projective::quad([0.0, 0.0, 120.0, 90.0], [[10.0, 5.0], [110.0, 0.0], [120.0, 90.0], [0.0, 80.0]]).unwrap();
    h.transform(id, &q, &Resampling::with(Sampler::Bilinear), Parts::Both).unwrap();
    h.move_selected(id, false, 4, 4).unwrap();
    h.transform_selected(id, false, &q, &Resampling::default()).unwrap();
    h.select(SelectOp::Translate { dx: 3, dy: -2 }, Combine::Replace).unwrap();
    h.select(SelectOp::Transform { map: q, nearest: true }, Combine::Replace).unwrap();
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    assert_eq!(
        names,
        [
            "move",
            "free transform",
            "rotate layer 180",
            "free transform",
            "free transform",
            "move selection contents",
            "transform selection contents",
            "move selection",
            "transform selection"
        ]
    );
    for (s, name) in h.steps().iter().zip(&names).take(3) {
        assert!(s.bytes < 1024, "{name}: {} bytes", s.bytes);
    }
    assert!(h.steps()[3].bytes > 4 * 120 * 90 / 2, "a resampled layer keeps the old raster");
    while h.can_undo() {
        h.undo().unwrap();
    }
    assert!(*h.document() == d);
    for (o, name) in [
        (Orientation::MirrorHorizontal, "flip layer horizontal"),
        (Orientation::MirrorVertical, "flip layer vertical"),
        (Orientation::Rotate90, "rotate layer 90"),
        (Orientation::Rotate270, "rotate layer 270"),
        (Orientation::Transpose, "transpose layer"),
        (Orientation::Transverse, "transverse layer"),
    ] {
        assert_eq!(Command::OrientLayer { id, orientation: o, parts: Parts::Both }.name(), name);
    }
}

/// Every canvas tile whose flattened pixels differ must be marked (a new canvas size marks every tile).
fn marked(before: &Raster, d: &Document, since: u64, what: &str) {
    let after = flat(d);
    let marks = d.changed_since(since);
    if before.bounds() != after.bounds() || before.format() != after.format() {
        let tiles = (d.width().div_ceil(256) * d.height().div_ceil(256)) as usize;
        assert_eq!(marks.len(), tiles, "{what}: a new canvas marks every tile");
        return;
    }
    let tx = d.width().div_ceil(256);
    for t in 0..tx * d.height().div_ceil(256) {
        let (x, y) = ((t % tx) * 256, (t / tx) * 256);
        let r =
            Rect { x: x as i32, y: y as i32, w: (d.width() - x).min(256) as i32, h: (d.height() - y).min(256) as i32 };
        if before.crop(r).unwrap() != after.crop(r).unwrap() {
            assert!(marks.contains(&r), "{what}: tile {r:?} changed but is not marked");
        }
    }
}

#[test]
fn random_sessions_undo_to_the_start_and_redo_to_the_end() {
    for seed in 0..10u64 {
        let start = doc(seed, if seed.is_multiple_of(3) { 300 } else { 64 }, 40);
        let mut h = History::new(start.clone(), HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
        h.record_hashed();
        let mut rng = Lcg(seed * 13 + 7);
        let mut states = vec![start.clone()];
        let mut view = Renderer::new();
        let mut made = 0;
        for _ in 0..18 {
            let c = match rng.below(3) {
                0 => command(&mut rng, h.document()),
                1 => {
                    let (op, combine) = doc_fix::select_op(&mut rng, h.document());
                    Command::Select { op, combine }
                }
                _ => match layer_transform(&mut rng, h.document()) {
                    Some(c) => c,
                    None => command(&mut rng, h.document()),
                },
            };
            let before = h.document().clone();
            let (f0, s0, n0) = (flat(&before), before.stamp(), h.undo_count());
            match h.apply(c.clone()) {
                Ok(_) if h.undo_count() > n0 => {
                    marked(&f0, h.document(), s0, &format!("seed {seed} {}", c.name()));
                    states.push(h.document().clone());
                    made += 1;
                }
                Ok(_) => assert!(*h.document() == before, "seed {seed}: {} made no step but changed", c.name()),
                Err(_) => assert!(*h.document() == before, "seed {seed}: a failing {} changed the document", c.name()),
            }
            if rng.below(6) == 0 && h.undo().unwrap() {
                states.pop();
            }
        }
        assert!(made > 4, "seed {seed}: {made} steps");
        let end = h.document().clone();
        let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
        view.render(&end, end.bounds(), &Default::default()).unwrap();
        for i in (0..states.len() - 1).rev() {
            let (f0, s0) = (flat(h.document()), h.document().stamp());
            assert!(h.undo().unwrap());
            marked(&f0, h.document(), s0, &format!("seed {seed} undo to {i}"));
            assert!(*h.document() == states[i], "seed {seed}: undo to {i}");
            let seen = view.render(h.document(), h.document().bounds(), &Default::default()).unwrap();
            assert!(seen == flat(h.document()), "seed {seed}: the renderer after undo to {i}");
        }
        assert!(*h.document() == start);
        for (i, s) in states.iter().enumerate().skip(1) {
            let (f0, s0) = (flat(h.document()), h.document().stamp());
            assert!(h.redo().unwrap());
            marked(&f0, h.document(), s0, &format!("seed {seed} redo to {i}"));
            assert!(h.document() == s, "seed {seed}: redo to {i}");
        }
        assert!(*h.document() == end);

        let script = h.take_script().unwrap();
        let text = script.to_text().unwrap();
        let back = Script::from_text(&text, &Default::default()).unwrap();
        for threads in [1, 3] {
            let mut p = History::new(start.clone(), Default::default());
            p.set_threads(threads);
            back.play(&mut p, &PlayOptions::default()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            assert!(*p.document() == end, "seed {seed}, {threads} threads");
            let got: Vec<String> = p.steps().iter().map(|s| s.name.clone()).collect();
            assert_eq!(got, names, "seed {seed}, {threads} threads");
        }
    }
}

#[test]
fn scripts_write_the_layer_transforms() {
    let start = doc(1, 40, 30);
    let id = start
        .ids()
        .into_iter()
        .find(|&i| matches!(start.layer(i).unwrap().content, Content::Pixels { .. }) && !start.layer(i).unwrap().locked)
        .unwrap();
    let mut h = History::new(start.clone(), Default::default());
    h.record();
    let q = Projective::quad([0.0, 0.0, 40.0, 30.0], [[1.0, 2.0], [38.0, 0.0], [40.0, 30.0], [0.5, 27.0]]).unwrap();
    h.translate(id, 3, -2, Parts::Content).unwrap();
    h.transform(id, &q, &Resampling::with(Sampler::Mitchell), Parts::Both).unwrap();
    h.orient_layer(id, Orientation::Transpose, Parts::Both).unwrap();
    h.move_selected(id, false, -1, 2).unwrap();
    h.transform_selected(id, false, &Projective::from(Affine::rotate(5.0)), &Resampling::default()).unwrap();
    h.select(SelectOp::Translate { dx: 2, dy: 1 }, Combine::Replace).unwrap();
    h.select(SelectOp::Transform { map: Projective::from(Affine::scale(0.5, 0.75)), nearest: true }, Combine::Replace)
        .unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    let n = id.get();
    let flat_text = text.replace(['\n', ' '], "");
    for part in [
        format!(r#"{{"translate": {{"id": {n}, "dx": 3, "dy": -2, "parts": "content"}}}}"#),
        format!(r#"{{"transform": {{"id": {n}, "matrix": ["#),
        r#""sampler": "mitchell"}}"#.to_string(),
        format!(r#"{{"orient_layer": {{"id": {n}, "orientation": "transpose"}}}}"#),
        format!(r#"{{"move_selected": {{"id": {n}, "dx": -1, "dy": 2}}}}"#),
        format!(r#"{{"transform_selected": {{"id": {n}, "matrix": ["#),
        r#"{"select": {"op": {"translate": [2, 1]}}}"#.to_string(),
        r#"{"select": {"op": {"transform": {"matrix": [0.5, 0.0, 0.0, 0.0, 0.75, 0.0, 0.0, 0.0, 1.0], "nearest": true}}}}"#
            .to_string(),
    ] {
        assert!(flat_text.contains(&part.replace(' ', "")), "{part} in\n{text}");
    }
    let back = Script::from_text(&text, &Default::default()).unwrap();
    let mut p = History::new(start, Default::default());
    back.play(&mut p, &Default::default()).unwrap();
    assert!(*p.document() == *h.document());
    for (bad, good) in [
        (r#"{"translate": {"id": 1, "dx": 1, "dy": 2}}"#, true),
        (r#"{"translate": {"id": 1, "dx": 1}}"#, false),
        (r#"{"translate": {"id": 1, "dx": 1, "dy": 2, "parts": "all"}}"#, false),
        (r#"{"transform": {"id": 1, "matrix": [1, 0, 0, 0, 1, 0, 0, 0]}}"#, false),
        (r#"{"transform": {"id": 1, "matrix": [1, 0, 0, 0, 1, 0, 0, 0, 1e999]}}"#, false),
        (r#"{"orient_layer": {"id": 0, "orientation": "rotate90"}}"#, false),
        (r#"{"move_selected": {"id": 1, "mask": 3, "dx": 0, "dy": 0}}"#, false),
        (r#"{"select": {"op": {"translate": [1]}}}"#, false),
        (r#"{"select": {"op": {"transform": {"matrix": [1, 0, 0, 0, 1, 0, 0, 0, 1], "nearest": true}}}}"#, true),
    ] {
        let head = r#""format": "brightkiln_session", "version": 1"#;
        let canvas = r#""canvas": {"width": 4, "height": 4, "depth": 8}"#;
        let t = format!(r#"{{{head}, {canvas}, "entries": [{{"step": {{"name": "x", "commands": [{bad}]}}}}]}}"#);
        assert_eq!(Script::from_text(&t, &Default::default()).is_ok(), good, "{bad}");
    }
}

#[test]
fn hostile_values_fail_cleanly() {
    let d = doc(2, 30, 20);
    let id = d
        .ids()
        .into_iter()
        .find(|&i| matches!(d.layer(i).unwrap().content, Content::Pixels { .. }) && !d.layer(i).unwrap().locked)
        .unwrap();
    let how = Resampling::default();
    let mut e = d.clone();
    let bad = [
        Projective { a: f64::NAN, ..Projective::IDENTITY },
        Projective { c: f64::INFINITY, ..Projective::IDENTITY },
        Projective { a: 0.0, b: 0.0, d: 0.0, e: 0.0, ..Projective::IDENTITY },
        Projective { g: -1.0, ..Projective::IDENTITY },
        Projective { i: -1.0, ..Projective::IDENTITY },
        Projective::from(Affine::scale(1e9, 1e9)),
        Projective::from(Affine::translate(1e300, 0.0)),
    ];
    for (k, m) in bad.iter().enumerate() {
        assert!(e.transform(id, m, &how, Parts::Both).is_err(), "{m:?}");
        assert!(e.transform_selected(id, false, m, &how).is_err(), "{m:?}");
        if k < 5 {
            // (a huge scale of the selection onto the canvas is sound)
            assert!(e.select(SelectOp::Transform { map: *m, nearest: false }, Combine::Replace).is_err(), "{m:?}");
        }
    }
    // (one move may still fit, from the layer's place: a second cannot)
    let far = |e: &Document, dx: i32, dy: i32| {
        let mut x = e.clone();
        let one = x.translate(id, dx, dy, Parts::Both);
        one.is_err() || x.translate(id, dx, dy, Parts::Both).is_err()
    };
    assert!(far(&e, i32::MAX, 0));
    assert!(far(&e, 0, i32::MIN));
    assert!(e.move_selected(id, false, i32::MAX, 0).is_err());
    assert!(
        e.transform_selected(id, true, &Projective::IDENTITY, &how).is_err() || d.layer(id).unwrap().mask.is_some()
    );
    assert!(e.translate(LayerId::from_u64(9999), 1, 1, Parts::Both).is_err());
    assert!(e.orient_layer(LayerId::from_u64(9999), Orientation::Rotate90, Parts::Both).is_err());
    assert!(e == d, "failures changed the document");
    // no selection: the contents cannot be lifted
    let mut e = d.clone();
    e.select(SelectOp::None, Combine::Replace).unwrap();
    let before = e.clone();
    assert!(e.move_selected(id, false, 1, 1).is_err());
    assert!(e.transform_selected(id, false, &Projective::from(Affine::rotate(3.0)), &how).is_err());
    assert!(e == before);
    // locks
    let mut e = d.clone();
    e.edit(id, |l| l.locked = true).unwrap();
    let before = e.clone();
    assert!(e.translate(id, 1, 0, Parts::Both).is_err());
    assert!(e.orient_layer(id, Orientation::Rotate90, Parts::Both).is_err());
    assert!(e.move_selected(id, false, 1, 0).is_err());
    assert!(e == before);
    // through the history: no steps
    let mut h = History::new(d.clone(), Default::default());
    assert!(h.apply(Command::Transform { id, map: bad[0], how, parts: Parts::Both }).is_err());
    assert!(h.apply(Command::Translate { id, dx: i32::MAX, dy: 0, parts: Parts::Both }).is_err());
    assert_eq!(h.undo_count(), 0);
    // a perspective whose far side goes to a point is refused, a strong but sound one works
    let mut e = Document::new(64, 48, Depth::U8).unwrap();
    let id = e.push(Layer::pixels("p", doc_fix::picture(&mut Lcg(3), 64, 48, Depth::U8, false))).unwrap();
    assert!(Projective::quad([0.0, 0.0, 64.0, 48.0], [[30.0, 0.0], [30.0, 0.0], [64.0, 48.0], [0.0, 48.0]]).is_err());
    let q = Projective::quad([0.0, 0.0, 64.0, 48.0], [[31.0, 0.0], [33.0, 0.0], [64.0, 48.0], [0.0, 48.0]]).unwrap();
    e.transform(id, &q, &how, Parts::Both).unwrap();
    // a layer far off the canvas cannot be moved past the offset range
    let mut e = Document::new(10, 10, Depth::U8).unwrap();
    let id = e
        .push(Layer::pixels_at("far", Raster::new(4, 4, doc_fix::fmt_of(Depth::U8)).unwrap(), i32::MAX - 5, 0))
        .unwrap();
    let before = e.clone();
    assert!(e.translate(id, 10, 0, Parts::Both).is_err());
    assert!(e.transform(id, &Projective::from(Affine::translate(10.0, 0.0)), &how, Parts::Both).is_err());
    assert!(e == before);
}

#[test]
fn groups_move_every_layer_and_adjustments_only_their_mask() {
    let mut d = Document::new(20, 20, Depth::U8).unwrap();
    let fmt = doc_fix::fmt_of(Depth::U8);
    let g = d.push(Layer::group("g")).unwrap();
    let a = d
        .insert(Some(g), 0, Layer::pixels_at("a", doc_fix::picture(&mut Lcg(1), 5, 5, Depth::U8, false), 2, 2))
        .unwrap();
    let b = d
        .insert(Some(g), 1, Layer::pixels_at("b", doc_fix::picture(&mut Lcg(2), 4, 3, Depth::U8, false), 9, 6))
        .unwrap();
    let adj = d.push(Layer::adjustment("inv", doc_fix::adjustment(&mut Lcg(4)))).unwrap();
    let mask = LayerMask::new(Raster::new(6, 6, d.mask_format()).unwrap(), 1, 1);
    d.edit(g, |l| l.mask = Some(mask.clone())).unwrap();
    let start = d.clone();
    d.translate(g, 3, 4, Parts::Content).unwrap();
    let off = |d: &Document, id: LayerId| match &d.layer(id).unwrap().content {
        Content::Pixels { x, y, .. } => (*x, *y),
        _ => unreachable!(),
    };
    assert_eq!((off(&d, a), off(&d, b)), ((5, 6), (12, 10)));
    assert_eq!(d.layer(g).unwrap().mask.as_ref().map(|m| (m.x, m.y)), Some((1, 1)));
    d.translate(g, -3, -4, Parts::Mask).unwrap();
    assert_eq!(d.layer(g).unwrap().mask.as_ref().map(|m| (m.x, m.y)), Some((-2, -3)));
    assert!(d.translate(adj, 1, 1, Parts::Both).is_err(), "an adjustment without a mask has nothing to move");
    assert!(d.translate(adj, 1, 1, Parts::Content).is_err());
    d.edit(adj, |l| l.mask = Some(mask.clone())).unwrap();
    d.translate(adj, 2, 0, Parts::Both).unwrap();
    assert_eq!(d.layer(adj).unwrap().mask.as_ref().map(|m| (m.x, m.y)), Some((3, 1)));
    let _ = (start, fmt);
}
