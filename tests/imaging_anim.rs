//! The animation type: composing frames (disposal, blending, backgrounds, 8 and 16 bits), building animations
//! from pictures, and checking them.

use brightkiln::imaging::{
    AnimFrame, AnimatedRaster, Blend, ComposeBackground, ComposeOptions, Delay, Depth, Dispose, ErrorKind, ImageMeta,
    Mode, OverMath, PixelFormat, Raster,
};

fn solid(w: u32, h: u32, c: [u8; 4]) -> Raster {
    let px: Vec<u8> = (0..w * h).flat_map(|_| c).collect();
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let b = r.to_bytes();
    let i = ((y * r.width() + x) * 4) as usize;
    [b[i], b[i + 1], b[i + 2], b[i + 3]]
}

fn all(a: &AnimatedRaster, o: &ComposeOptions) -> Vec<Raster> {
    a.canvases(o).unwrap().map(Result::unwrap).collect()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR: [u8; 4] = [0; 4];

#[test]
fn disposal_leaves_clears_or_restores() {
    let mut a = AnimatedRaster::new(4, 1);
    a.frames.push(AnimFrame::new(solid(4, 1, RED), Delay::from_ms(10)));
    a.frames.push(AnimFrame {
        x: 1,
        dispose: Dispose::Previous,
        ..AnimFrame::new(solid(2, 1, BLUE), Delay::from_ms(10))
    });
    a.frames.push(AnimFrame {
        x: 2,
        dispose: Dispose::Background,
        ..AnimFrame::new(solid(2, 1, [0, 255, 0, 255]), Delay::from_ms(10))
    });
    a.frames.push(AnimFrame { x: 0, blend: Blend::Over, ..AnimFrame::new(solid(1, 1, CLEAR), Delay::from_ms(10)) });
    let c = all(&a, &ComposeOptions::default());
    assert_eq!(c.len(), 4);
    assert_eq!((px(&c[1], 0, 0), px(&c[1], 1, 0), px(&c[1], 3, 0)), (RED, BLUE, RED));
    // frame 1's rectangle is put back as it was before it: red; frame 2 draws green there
    assert_eq!((px(&c[2], 1, 0), px(&c[2], 2, 0)), (RED, [0, 255, 0, 255]));
    // frame 2 is cleared after it is shown; a clear frame drawn over changes nothing
    assert_eq!((px(&c[3], 0, 0), px(&c[3], 1, 0), px(&c[3], 2, 0), px(&c[3], 3, 0)), (RED, RED, CLEAR, CLEAR));
    // the file's background colour, when asked
    a.background = Some([9, 8, 7, 255]);
    let o = ComposeOptions { background: ComposeBackground::FileColour, ..Default::default() };
    let c = all(&a, &o);
    assert_eq!(px(&c[3], 3, 0), [9, 8, 7, 255]);
    // a previous-disposed first frame goes back to the empty canvas
    let mut b = AnimatedRaster::new(2, 1);
    b.frames.push(AnimFrame { dispose: Dispose::Previous, ..AnimFrame::new(solid(2, 1, RED), Delay::from_ms(10)) });
    b.frames.push(AnimFrame { blend: Blend::Over, ..AnimFrame::new(solid(1, 1, BLUE), Delay::from_ms(10)) });
    let c = all(&b, &o);
    assert_eq!((px(&c[1], 0, 0), px(&c[1], 1, 0)), (BLUE, CLEAR));
    assert_eq!(b.compose_frame(1, &o).unwrap(), c[1]);
}

#[test]
fn blending_over_and_source() {
    let mut a = AnimatedRaster::new(2, 1);
    a.frames.push(AnimFrame::new(solid(2, 1, [0, 0, 255, 255]), Delay::from_ms(10)));
    a.frames
        .push(AnimFrame { blend: Blend::Over, ..AnimFrame::new(solid(1, 1, [255, 0, 0, 128]), Delay::from_ms(10)) });
    a.frames.push(AnimFrame { x: 1, ..AnimFrame::new(solid(1, 1, [255, 0, 0, 128]), Delay::from_ms(10)) });
    let c = all(&a, &ComposeOptions::default());
    assert_eq!(px(&c[1], 0, 0), [128, 0, 127, 255]); // 255 * 128/255 and 255 * 127/255, rounded
    assert_eq!(px(&c[2], 1, 0), [255, 0, 0, 128]); // replaced, alpha included
    let lw = ComposeOptions { over: OverMath::Libwebp, ..Default::default() };
    assert_eq!(px(&all(&a, &lw)[1], 0, 0), [127, 0, 126, 255]);
    // over a clear canvas, a partly clear pixel stays as it is
    let mut b = AnimatedRaster::new(1, 1);
    b.frames.push(AnimFrame { blend: Blend::Over, ..AnimFrame::new(solid(1, 1, [10, 20, 30, 40]), Delay::from_ms(1)) });
    assert_eq!(px(&all(&b, &ComposeOptions::default())[0], 0, 0), [10, 20, 30, 40]);
    // 16-bit canvases: the same within rounding, at 16 bits
    let w = ComposeOptions { format: PixelFormat::RGBA16, ..Default::default() };
    let c16 = all(&a, &w);
    assert_eq!(c16[1].format(), PixelFormat::RGBA16);
    let back = c16[1].convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    for (p, q) in px(&back, 0, 0).iter().zip([128u8, 0, 127, 255]) {
        assert!((*p as i32 - q as i32).abs() <= 1);
    }
    assert!(a.canvases(&ComposeOptions { format: PixelFormat::RGB8, ..Default::default() }).is_err());
}

#[test]
fn frames_of_any_format_are_composed() {
    let mut idx = Raster::from_bytes(2, 1, PixelFormat::new(Mode::Indexed, Depth::U8), &[0, 1]).unwrap();
    idx.set_palette(vec![[1, 2, 3, 255], [0, 0, 0, 0]]).unwrap();
    let mut grey = Raster::new(1, 1, PixelFormat::GREY16).unwrap();
    grey.fill([0.5, 0.5, 0.5, 1.0]);
    let lin = solid(1, 1, [255, 255, 255, 255]).convert(PixelFormat::RGBA_F32, &Default::default()).unwrap();
    let mut a = AnimatedRaster::new(3, 1);
    a.frames.push(AnimFrame { blend: Blend::Over, ..AnimFrame::new(idx, Delay::from_ms(1)) });
    a.frames.push(AnimFrame { x: 2, ..AnimFrame::new(grey, Delay::from_ms(1)) });
    a.frames.push(AnimFrame { x: 1, ..AnimFrame::new(lin, Delay::from_ms(1)) });
    let c = all(&a, &ComposeOptions::default());
    assert_eq!((px(&c[0], 0, 0), px(&c[0], 1, 0)), ([1, 2, 3, 255], CLEAR));
    assert_eq!(px(&c[1], 2, 0), [128, 128, 128, 255]);
    assert_eq!(px(&c[2], 1, 0), [255, 255, 255, 255]);
}

#[test]
fn checks_and_iteration() {
    let mut a = AnimatedRaster::new(3, 3);
    assert_eq!(a.validate().unwrap_err().message, "the animation has no frames");
    a.frames.push(AnimFrame::new(solid(3, 3, RED), Delay::from_ms(1)));
    a.frames.push(AnimFrame { y: 2, ..AnimFrame::new(solid(1, 2, RED), Delay::from_ms(1)) });
    assert_eq!(a.validate().unwrap_err().message, "frame 1 does not fit on the 3 x 3 canvas");
    assert!(a.canvases(&ComposeOptions::default()).is_err());
    a.frames[1].y = 1;
    a.validate().unwrap();
    let it = a.canvases(&ComposeOptions::default()).unwrap();
    assert_eq!(it.size_hint(), (2, Some(2)));
    assert_eq!(a.compose_frame(2, &Default::default()).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(AnimatedRaster::new(0, 4).validate().unwrap_err().message, "the canvas has no pixels");
    assert_eq!(a.frames[1].rect(), brightkiln::Rect { x: 0, y: 1, w: 1, h: 2 });
    let s = AnimatedRaster::still_image(solid(2, 2, BLUE), ImageMeta::default());
    assert_eq!((s.width, s.plays, s.frames.len(), s.frames[0].blend), (2, 1, 1, Blend::Source));
}

#[test]
fn delays() {
    assert_eq!(Delay::from_centis(7).secs_f64(), 0.07);
    assert_eq!(Delay { num: 1, den: 0 }.denominator(), 100);
    assert_eq!(Delay { num: 2, den: 3 }.ms_rounded(), 667);
    assert_eq!(Delay { num: 1, den: 200 }.centis_rounded(), 1); // halves up
    assert_eq!(Delay { num: u32::MAX, den: 1 }.ms_rounded(), u32::MAX as u64 * 1000);
    assert_ne!(Delay { num: 1, den: 10 }, Delay { num: 10, den: 100 });
}

#[test]
fn animations_from_pictures() {
    let a = solid(5, 4, RED);
    let mut b = a.clone();
    b.set_pixel(1, 1, [0.0, 0.0, 1.0, 1.0]);
    b.set_pixel(3, 2, [0.0, 0.0, 1.0, 1.0]);
    let c = b.clone();
    let pics = vec![(a.clone(), Delay::from_ms(1)), (b.clone(), Delay::from_ms(2)), (c.clone(), Delay::from_ms(3))];
    let anim = AnimatedRaster::from_canvases(pics.clone(), true).unwrap();
    let r: Vec<(u32, u32, u32, u32)> =
        anim.frames.iter().map(|f| (f.x, f.y, f.raster.width(), f.raster.height())).collect();
    assert_eq!(r, vec![(0, 0, 5, 4), (1, 1, 3, 2), (0, 0, 1, 1)]);
    assert_eq!(anim.frames[2].delay, Delay::from_ms(3));
    assert_eq!(all(&anim, &Default::default()), vec![a.clone(), b.clone(), c.clone()]);
    let whole = AnimatedRaster::from_canvases(pics, false).unwrap();
    assert!(whole.frames.iter().all(|f| f.raster.width() == 5));
    // indexed pictures keep their palette in the cropped frames
    let mut i1 = Raster::from_bytes(3, 1, PixelFormat::new(Mode::Indexed, Depth::U8), &[0, 0, 0]).unwrap();
    i1.set_palette(vec![RED, BLUE]).unwrap();
    let mut i2 = i1.clone();
    i2.set_pixel(2, 0, [0.0, 0.0, 1.0, 1.0]);
    let ia =
        AnimatedRaster::from_canvases(vec![(i1.clone(), Delay::from_ms(1)), (i2, Delay::from_ms(1))], true).unwrap();
    assert_eq!((ia.frames[1].x, ia.frames[1].raster.palette()), (2, &[RED, BLUE][..]));
    // pictures must match the first
    let e = AnimatedRaster::from_canvases(
        vec![(a.clone(), Delay::from_ms(1)), (solid(5, 5, RED), Delay::from_ms(1))],
        true,
    );
    assert_eq!(e.unwrap_err().message, "picture 1 is not the size of the first");
    let rgb = a.convert(PixelFormat::RGB8, &Default::default()).unwrap();
    assert!(AnimatedRaster::from_canvases(vec![(a, Delay::from_ms(1)), (rgb, Delay::from_ms(1))], true).is_err());
    assert!(AnimatedRaster::from_canvases(Vec::new(), true).is_err());
}
