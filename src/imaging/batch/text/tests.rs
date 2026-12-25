//! Round trips of every step and option, errors, and agreement with the operations' own checks.

use super::steps::STEP_NAMES;
use super::*;
use crate::data::{Document, ReadOptions, WriteOptions};
use crate::imaging::adjust::{
    AdjustOptions, AutoLevels, BrightnessContrast, ChannelMixer, ColorBalance, Curve, Curves, Equalize, EqualizeBy,
    Exposure, Gamma, Greyscale, Hsl, Level, Levels, Posterize, Threshold, Vibrance, WhiteBalance,
};
use crate::imaging::batch::{
    Anchor, ApplyOptions, CustomStep, MetaEdit, MetaParts, Overlay, OverlayScale, ProfileConversion, Region, Size, Step,
};
use crate::imaging::color::Profile;
use crate::imaging::composite::{BlendMode, Composite, Mask, MaskChannel, PorterDuff};
use crate::imaging::filter::{
    AddNoise, BlurMethod, BoxBlur, Channels, Convolve, EdgeDetect, EdgeOperator, FilterOptions, GaussianBlur, Kernel,
    Light, Median, MorphOp, Morphology, NoiseKind, Shape, Sharpen, UnsharpMask,
};
use crate::imaging::resample::{Affine, Frame, Projective, Sampler, Transform};
use crate::imaging::{
    self, ColorSpace, ConvertOptions, Density, DensityUnit, Depth, DiffusionKernel, Dither, Edge, EncodeOptions,
    IccProfile, ImageMeta, Mode, Orientation, PixelFormat, QuantizeOptions, Raster, Timestamp,
};
use crate::surface::Rect;
use std::collections::HashMap;
use std::sync::Arc;

/// The i-th of `v`, cycling.
fn pick<T: Clone>(v: &[T], i: usize) -> T {
    v[i % v.len()].clone()
}

fn edge(i: usize) -> Edge {
    pick(
        &[
            Edge::Clamp,
            Edge::Wrap,
            Edge::Mirror,
            Edge::Reflect,
            Edge::Transparent,
            Edge::Constant([0.25, -0.0, 1.5, 0.1]),
        ],
        i,
    )
}

fn light(i: usize) -> Light {
    pick(&[Light::Auto, Light::Linear, Light::Stored], i)
}

const KERNELS: [DiffusionKernel; 7] = [
    DiffusionKernel::FloydSteinberg,
    DiffusionKernel::JarvisJudiceNinke,
    DiffusionKernel::Stucki,
    DiffusionKernel::Burkes,
    DiffusionKernel::Sierra,
    DiffusionKernel::SierraLite,
    DiffusionKernel::Atkinson,
];

fn dither(i: usize) -> Dither {
    match i % 4 {
        0 => Dither::None,
        1 => Dither::Ordered { size: pick(&[2, 4, 8, 16], i / 4), amount: None },
        2 => Dither::Ordered { size: 4, amount: Some(0.3) },
        _ => Dither::Diffusion { kernel: pick(&KERNELS, i / 4), serpentine: i % 8 == 3 },
    }
}

fn fo(i: usize) -> FilterOptions {
    FilterOptions { edge: edge(i), light: light(i), dither: dither(i), ..FilterOptions::default() }
}

fn ao(i: usize) -> AdjustOptions {
    AdjustOptions { light: light(i + 1), dither: dither(i + 2), ..AdjustOptions::default() }
}

fn anchor(i: usize) -> Anchor {
    pick(
        &[
            Anchor::TopLeft,
            Anchor::Top,
            Anchor::TopRight,
            Anchor::Left,
            Anchor::Centre,
            Anchor::Right,
            Anchor::BottomLeft,
            Anchor::Bottom,
            Anchor::BottomRight,
        ],
        i,
    )
}

fn sampler(i: usize) -> Sampler {
    pick(
        &[Sampler::Nearest, Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box],
        i,
    )
}

fn shape(i: usize) -> Shape {
    pick(
        &[
            Shape::Square,
            Shape::Disk,
            Shape::Custom { width: 3, height: 2, cells: vec![true, false, true, false, true, false] },
        ],
        i,
    )
}

fn kernel(i: usize) -> Kernel {
    match i % 4 {
        0 => Kernel::identity(),
        1 => Kernel::new(3, 2, vec![1.0, -2.5, 0.1, 0.0, 3.0, 1e-7]).unwrap().with_anchor(2, 0).unwrap(),
        2 => Kernel::separable(vec![1.0, 2.0, 1.0], vec![0.25, 0.5]).unwrap(),
        _ => Kernel::new(2, 2, vec![0.5; 4]).unwrap(),
    }
}

fn level(i: usize) -> Level {
    if i.is_multiple_of(2) {
        Level::default()
    } else {
        Level { in_black: 0.1, in_white: 0.9, gamma: 1.25, out_black: 0.05, out_white: 0.95 }
    }
}

fn curve(i: usize) -> Curve {
    if i.is_multiple_of(2) {
        Curve::default()
    } else {
        Curve { points: vec![[0.0, 0.1], [0.5, 0.6], [1.0, 0.9]] }
    }
}

const ORIENTATIONS: [Orientation; 8] = [
    Orientation::Normal,
    Orientation::MirrorHorizontal,
    Orientation::Rotate180,
    Orientation::MirrorVertical,
    Orientation::Transpose,
    Orientation::Rotate90,
    Orientation::Transverse,
    Orientation::Rotate270,
];

const BLENDS: [BlendMode; 19] = [
    BlendMode::Normal,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::ColorDodge,
    BlendMode::ColorBurn,
    BlendMode::HardLight,
    BlendMode::SoftLight,
    BlendMode::Difference,
    BlendMode::Exclusion,
    BlendMode::Add,
    BlendMode::Subtract,
    BlendMode::Divide,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Luminosity,
];

const OPS: [PorterDuff; 13] = [
    PorterDuff::Clear,
    PorterDuff::Source,
    PorterDuff::Destination,
    PorterDuff::Over,
    PorterDuff::DestinationOver,
    PorterDuff::In,
    PorterDuff::DestinationIn,
    PorterDuff::Out,
    PorterDuff::DestinationOut,
    PorterDuff::Atop,
    PorterDuff::DestinationAtop,
    PorterDuff::Xor,
    PorterDuff::Lighter,
];

/// The test files: two pictures and an ICC profile, by name.
struct Files {
    logo: Raster,
    mask: Raster,
    icc: Vec<u8>,
    wide: Vec<u8>,
    map: HashMap<String, Vec<u8>>,
}

fn files() -> Files {
    let mut logo = Raster::new(5, 3, PixelFormat::RGBA8).unwrap();
    logo.fill([0.2, 0.4, 0.6, 0.8]);
    let mut mask = Raster::new(5, 3, PixelFormat::new(Mode::GreyAlpha, Depth::U8)).unwrap();
    mask.fill([0.5, 0.5, 0.5, 0.25]);
    let enc = |r: &Raster| imaging::encode(r, &ImageMeta::default(), &EncodeOptions::Qoi).unwrap();
    let icc: Vec<u8> = (0..200u32).map(|v| (v * 7 % 251) as u8).collect();
    let mut map = HashMap::new();
    map.insert("logo.qoi".to_string(), enc(&logo));
    map.insert("pics/mask.qoi".to_string(), enc(&mask));
    map.insert("p.icc".to_string(), icc.clone());
    let prim = crate::imaging::color::Primaries {
        white: [0.3457, 0.3585],
        red: [0.7347, 0.2653],
        green: [0.1596, 0.8404],
        blue: [0.0366, 0.0001],
    };
    let wide = Profile::rgb(&prim, crate::imaging::color::Curve::Gamma(1.8), "wide").unwrap().icc().to_vec();
    map.insert("w.icc".to_string(), wide.clone());
    // the same pictures as read back
    let logo = imaging::decode(&map["logo.qoi"], &Default::default()).unwrap().raster;
    let mask = imaging::decode(&map["pics/mask.qoi"], &Default::default()).unwrap().raster;
    Files { logo, mask, icc, wide, map }
}

fn load_options(f: &Files) -> LoadOptions {
    let map = f.map.clone();
    let read = move |p: &Path| {
        map.get(p.to_str().unwrap_or("")).cloned().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
    };
    LoadOptions { files: Some(Arc::new(read)), ..LoadOptions::default() }
}

/// The variant's index in [`Step`], with no wildcard: a new variant fails to compile here until it has samples.
fn variant_index(s: &Step) -> usize {
    match s {
        Step::AutoOrient => 0,
        Step::Orient(_) => 1,
        Step::Rotate { .. } => 2,
        Step::Crop(_) => 3,
        Step::Pad { .. } => 4,
        Step::PadTo { .. } => 5,
        Step::Resize { .. } => 6,
        Step::GaussianBlur(_) => 7,
        Step::BoxBlur(_) => 8,
        Step::Sharpen(_) => 9,
        Step::UnsharpMask(_) => 10,
        Step::Convolve(_) => 11,
        Step::Median(_) => 12,
        Step::Morphology(_) => 13,
        Step::AddNoise(_) => 14,
        Step::DetectEdges(_) => 15,
        Step::BrightnessContrast(_) => 16,
        Step::Exposure(_) => 17,
        Step::Gamma(_) => 18,
        Step::Levels(_) => 19,
        Step::Curves(_) => 20,
        Step::Invert(_) => 21,
        Step::Posterize(_) => 22,
        Step::Threshold(_) => 23,
        Step::Hsl(_) => 24,
        Step::Vibrance(_) => 25,
        Step::ColorBalance(_) => 26,
        Step::WhiteBalance(_) => 27,
        Step::Greyscale(_) => 28,
        Step::ChannelMixer(_) => 29,
        Step::AutoLevels(_) => 30,
        Step::AutoContrast(_) => 31,
        Step::Equalize(_) => 32,
        Step::SetAlpha { .. } => 33,
        Step::MultiplyAlpha { .. } => 34,
        Step::Overlay(_) => 35,
        Step::Convert { .. } => 36,
        Step::Quantize(_) => 37,
        Step::Transform { .. } => 38,
        Step::ResizeBy { .. } => 39,
        Step::CropSubpixel { .. } => 40,
        Step::AlphaToGrey => 41,
        Step::AlphaFromGrey { .. } => 42,
        Step::Meta(_) => 43,
        Step::Custom(_) => 44,
        Step::Project { .. } => 45,
        Step::ConvertProfile(_) => 46,
    }
}

/// The i-th sample of every step with a text form (i = 0: the defaults where a step has them).
fn samples(i: usize, f: &Files) -> Vec<Step> {
    let k = i as f32;
    let sizes = [
        Size::Exact(10, 20),
        Size::Width(30),
        Size::Height(1),
        Size::Fit(64, 48),
        Size::Fill(5, 5),
        Size::LongEdge(1200),
        Size::ShortEdge(7),
        Size::Scale(0.1),
    ];
    let regions = [
        Region::Rect(Rect { x: -3, y: 4, w: 10, h: 1 }),
        Region::Fraction([0.1, 0.2, 0.5, 0.25]),
        Region::Aspect { w: 16, h: 9, anchor: anchor(i) },
        Region::Aspect { w: 1, h: 1, anchor: Anchor::Centre },
    ];
    let frames = [Frame::Fit, Frame::Same, Frame::Rect(Rect { x: -5, y: 0, w: 0, h: 12 })];
    let noises = [
        NoiseKind::Gaussian { sigma: 0.05 },
        NoiseKind::Gaussian { sigma: 0.0 },
        NoiseKind::Uniform { amount: 2.5 },
        NoiseKind::SaltAndPepper { density: 1.0 },
    ];
    let channels = [Channels::All, Channels::Colour, Channels::Alpha, Channels::Mask(0b1010)];
    let scales = [OverlayScale::None, OverlayScale::Width(0.25), OverlayScale::Fixed(3, 1)];
    let meta = [
        MetaEdit::StripAll,
        MetaEdit::Strip(MetaParts::default()),
        MetaEdit::Strip(MetaParts { exif: true, raw: true, ..MetaParts::default() }),
        MetaEdit::KeepOnly(MetaParts::all()),
        MetaEdit::SetText { key: "Title".into(), value: "a \"quoted\" title, ünïcode\n".into() },
        MetaEdit::RemoveText(String::new()),
        MetaEdit::SetDensity(Density {
            x: 300,
            y: 72,
            unit: pick(&[DensityUnit::Unknown, DensityUnit::Meter, DensityUnit::Inch], i),
        }),
        MetaEdit::SetIcc(IccProfile {
            name: if i.is_multiple_of(2) { String::new() } else { "sRGB".into() },
            data: f.icc.clone(),
        }),
        MetaEdit::SetModified(Timestamp { year: 2026, month: 11, day: 20, hour: 23, minute: 59, second: 60 }),
    ];
    let formats = [
        PixelFormat::RGBA8,
        PixelFormat::GREY16,
        PixelFormat::RGBA_F32,
        PixelFormat::new(Mode::Rgb, Depth::F32).with_space(ColorSpace::Srgb),
        PixelFormat::new(Mode::Indexed, Depth::U8),
        PixelFormat::new(Mode::Cmyk, Depth::U8),
        PixelFormat::new(Mode::GreyAlpha, Depth::U16).with_space(ColorSpace::Linear),
    ];
    let def = i == 0;
    let mask = (!def).then(|| Mask {
        offset: (i % 2 == 1).then_some((-2, 7)),
        channel: pick(&[MaskChannel::Auto, MaskChannel::Grey, MaskChannel::Alpha, MaskChannel::Luma], i),
        ..Mask::new(f.mask.clone())
    });
    let qo = |i: usize| QuantizeOptions {
        colors: pick(&[256, 2, 16, 255], i),
        refine: pick(&[3, 0, 10], i),
        reserve: if i.is_multiple_of(2) { Vec::new() } else { vec![[0, 0, 0, 0], [255, 128, 1, 255]] },
        dither: dither(i),
        ..QuantizeOptions::default()
    };
    let steps = vec![
        Step::AutoOrient,
        Step::Orient(pick(&ORIENTATIONS, i)),
        Step::Rotate {
            degrees: pick(&[0.0, -0.0, 90.0, 33.333333333333336, -1e-300], i),
            transform: if def {
                Transform::default()
            } else {
                Transform { sampler: sampler(i), frame: pick(&frames, i), base: fo(i) }
            },
        },
        Step::Crop(pick(&regions, i)),
        if def {
            Step::Pad { left: 0, top: 0, right: 0, bottom: 0, edge: Edge::Clamp }
        } else {
            Step::Pad { left: i as u32, top: 0, right: 7, bottom: u32::MAX, edge: edge(i) }
        },
        Step::PadTo { width: 1 + i as u32, height: 9, anchor: anchor(i), edge: edge(i + 1) },
        Step::Resize {
            size: pick(&sizes, i),
            only_shrink: i % 2 == 1,
            options: if def {
                Default::default()
            } else {
                crate::imaging::resample::Resize {
                    sampler: sampler(i),
                    src: i.is_multiple_of(2).then_some([0.5, -1.0, 10.0, 0.25]),
                    base: fo(i),
                }
            },
        },
        Step::GaussianBlur(if def {
            GaussianBlur::default()
        } else {
            GaussianBlur {
                sigma_x: k * 0.7,
                sigma_y: 0.1,
                method: pick(&[BlurMethod::Auto, BlurMethod::Exact, BlurMethod::Boxes], i),
                base: fo(i),
            }
        }),
        Step::BoxBlur(if def { BoxBlur::default() } else { BoxBlur { radius_x: 3, radius_y: i as u32, base: fo(i) } }),
        Step::Sharpen(if def { Sharpen::default() } else { Sharpen { amount: -k, base: fo(i) } }),
        Step::UnsharpMask(if def {
            UnsharpMask::default()
        } else {
            UnsharpMask { amount: 2.0, sigma: 0.0, threshold: -0.5, base: fo(i) }
        }),
        Step::Convolve(if def {
            Convolve::default()
        } else {
            Convolve { kernel: kernel(i), bias: 0.125, base: fo(i) }
        }),
        Step::Median(if def { Median::default() } else { Median { radius: 255, shape: shape(i), base: fo(i) } }),
        Step::Morphology(if def {
            Morphology::default()
        } else {
            Morphology {
                op: pick(&[MorphOp::Dilate, MorphOp::Erode, MorphOp::Open, MorphOp::Close], i),
                radius: pick(&[0, 4096, 2], i),
                shape: shape(i),
                channels: pick(&channels, i),
                base: fo(i),
            }
        }),
        Step::AddNoise(if def {
            AddNoise::default()
        } else {
            AddNoise {
                kind: pick(&noises, i),
                seed: u64::MAX - i as u64,
                monochrome: true,
                alpha: i.is_multiple_of(2),
                base: fo(i),
            }
        }),
        Step::DetectEdges(if def {
            EdgeDetect::default()
        } else {
            let operator = pick(&[EdgeOperator::Sobel, EdgeOperator::Scharr, EdgeOperator::Laplacian], i);
            EdgeDetect { operator, scale: 3.0, direction: operator != EdgeOperator::Laplacian, base: fo(i) }
        }),
        Step::BrightnessContrast(if def {
            BrightnessContrast::default()
        } else {
            BrightnessContrast { brightness: -0.1, contrast: 0.0, pivot: 1e30, base: ao(i) }
        }),
        Step::Exposure(if def { Exposure::default() } else { Exposure { stops: 1.5, offset: -0.0, base: ao(i) } }),
        Step::Gamma(if def { Gamma::default() } else { Gamma { gamma: f32::MIN_POSITIVE, base: ao(i) } }),
        Step::Levels(if def {
            Levels::default()
        } else {
            Levels {
                master: level(i),
                red: level(i + 1),
                green: level(i),
                blue: level(i + 1),
                alpha: level(1),
                clip: false,
                base: ao(i),
            }
        }),
        Step::Curves(if def {
            Curves::default()
        } else {
            Curves {
                master: curve(i),
                red: curve(i + 1),
                green: curve(1),
                blue: curve(i),
                alpha: curve(i + 1),
                base: ao(i),
            }
        }),
        Step::Invert(if def { AdjustOptions::default() } else { ao(i) }),
        Step::Posterize(if def {
            Posterize::default()
        } else {
            Posterize { levels: pick(&[2, 65536, 7], i), base: ao(i) }
        }),
        Step::Threshold(if def {
            Threshold::default()
        } else {
            Threshold { level: -2.0, per_channel: true, base: ao(i) }
        }),
        Step::Hsl(if def { Hsl::default() } else { Hsl { hue: 400.0, saturation: 0.0, lightness: -1.0, base: ao(i) } }),
        Step::Vibrance(if def { Vibrance::default() } else { Vibrance { amount: 1.0, base: ao(i) } }),
        Step::ColorBalance(if def {
            ColorBalance::default()
        } else {
            ColorBalance {
                shadows: [-1.0, 0.0, 1.0],
                midtones: [0.1, 0.2, 0.3],
                highlights: [0.0; 3],
                preserve_luminosity: false,
                base: ao(i),
            }
        }),
        Step::WhiteBalance(if def {
            WhiteBalance::default()
        } else {
            WhiteBalance {
                temperature: 1667.0,
                target: 25000.0,
                tint: -0.25,
                gains: (i % 2 == 1).then_some([1.0, 0.0, 2.5]),
                base: ao(i),
            }
        }),
        Step::Greyscale(if def {
            Greyscale::default()
        } else {
            Greyscale { weights: [0.299, 0.587, 0.114], base: ao(i) }
        }),
        Step::ChannelMixer(if def {
            ChannelMixer::default()
        } else {
            let mut matrix = [[0.0f32; 5]; 4];
            matrix[0][4] = 0.5;
            matrix[3][3] = -1.0;
            ChannelMixer { matrix, base: ao(i) }
        }),
        Step::AutoLevels(if def { AutoLevels::default() } else { AutoLevels { clip: 0.0, base: ao(i) } }),
        Step::AutoContrast(if def { AutoLevels::default() } else { AutoLevels { clip: 0.49, base: ao(i) } }),
        Step::Equalize(if def {
            Equalize::default()
        } else {
            Equalize { by: pick(&[EqualizeBy::PerChannel, EqualizeBy::Luma], i), base: ao(i) }
        }),
        Step::SetAlpha { value: -k, base: if def { AdjustOptions::default() } else { ao(i) } },
        Step::MultiplyAlpha { factor: 1.0 + k, base: if def { AdjustOptions::default() } else { ao(i) } },
        Step::Overlay(Box::new(if def {
            Overlay::new(f.logo.clone(), Anchor::Centre)
        } else {
            Overlay {
                image: f.logo.clone(),
                anchor: anchor(i),
                margin: (i as i32, -4),
                scale: pick(&scales, i),
                composite: Composite {
                    x: -1,
                    y: i32::MAX,
                    op: pick(&OPS, i),
                    blend: pick(&BLENDS, i),
                    opacity: 0.5,
                    mask: mask.clone(),
                    luma_weights: [0.0, 1.0, 0.0],
                    base: ao(i),
                },
            }
        })),
        Step::Convert {
            format: pick(&formats, i),
            options: if def {
                ConvertOptions::default()
            } else {
                ConvertOptions {
                    background: Some([1.0, 1.0, 1.0, 0.5]),
                    luma_weights: [0.3, 0.6, 0.1],
                    luma_linear: true,
                    palette: (i % 2 == 1).then(|| vec![[0, 0, 0, 255], [255, 255, 255, 255]]),
                    dither: dither(i),
                    ..ConvertOptions::default()
                }
            },
        },
        Step::Quantize(if def { QuantizeOptions::default() } else { qo(i) }),
        Step::Transform {
            matrix: if def {
                Affine::IDENTITY
            } else {
                pick(&[Affine::rotate(33.0), Affine::shear(0.25, -1e-300).then(&Affine::translate(-0.5, 7.0))], i)
            },
            transform: if def {
                Transform::default()
            } else {
                Transform { sampler: sampler(i), frame: pick(&frames, i), base: fo(i) }
            },
        },
        Step::ResizeBy {
            sx: pick(&[1.0, 0.5, 1e-300, 3.75], i),
            sy: pick(&[2.0, 1.0, 0.1], i),
            options: if def {
                Default::default()
            } else {
                crate::imaging::resample::Resize {
                    sampler: sampler(i),
                    src: i.is_multiple_of(2).then_some([0.5, -1.0, 10.0, 0.25]),
                    base: fo(i),
                }
            },
        },
        Step::CropSubpixel {
            x: pick(&[0.0, -0.5, 1e9], i),
            y: pick(&[0.25, -0.0], i),
            width: pick(&[1, 7, 0], i),
            height: pick(&[3, 1], i),
            options: if def {
                Default::default()
            } else {
                crate::imaging::resample::Resize { sampler: sampler(i), src: None, base: fo(i) }
            },
        },
        Step::AlphaToGrey,
        Step::AlphaFromGrey { grey: f.mask.clone(), base: if def { AdjustOptions::default() } else { ao(i) } },
        Step::Meta(pick(&meta, i)),
        Step::Project {
            matrix: if def {
                Projective::IDENTITY
            } else {
                pick(
                    &[
                        Projective::quad([0.0, 0.0, 7.0, 5.0], [[1.0, 0.5], [6.0, 0.0], [7.5, 5.0], [-0.25, 4.0]])
                            .unwrap(),
                        Projective { g: 1e-300, i: 2.0, ..Projective::from(Affine::rotate(10.0)) },
                    ],
                    i,
                )
            },
            transform: if def {
                Transform::default()
            } else {
                Transform { sampler: sampler(i), frame: pick(&frames, i), base: fo(i) }
            },
        },
        Step::ConvertProfile(if def {
            ProfileConversion::to(Profile::srgb())
        } else {
            let wide = Profile::parse(&f.wide).unwrap();
            ProfileConversion {
                to: pick(&[Profile::display_p3(), wide.clone(), Profile::linear_srgb()], i),
                source: pick(&[None, Some(wide.clone()), Some(Profile::srgb())], i),
                assume: pick(&[Profile::linear_srgb(), wide, Profile::display_p3()], i),
                embed: i.is_multiple_of(2),
                keep_unsupported: i % 3 == 1,
            }
        }),
    ];
    steps
}

/// A pipeline of the samples with its files recorded.
fn pipeline(steps: Vec<Step>, f: &Files) -> Pipeline {
    let mut p = Pipeline::new();
    p.steps = steps;
    p.sources.image("logo.qoi", &f.logo);
    p.sources.image("pics/mask.qoi", &f.mask);
    p.sources.bytes("p.icc", &f.icc);
    p.sources.bytes("w.icc", &f.wide);
    p
}

/// Text, read back, written again: the same pipeline and the same text; and the same through the binary form.
fn round_trip(p: &Pipeline, o: &LoadOptions) -> String {
    let t = p.to_text("".as_ref()).unwrap_or_else(|e| panic!("writing {:?}: {e}", p.steps));
    let q = Pipeline::from_text(&t, o).unwrap_or_else(|e| panic!("reading {t}: {e}"));
    assert_eq!(&q, p, "{t}");
    assert_eq!(q.to_text("".as_ref()).unwrap(), t);
    let bin = p.to_data("".as_ref()).unwrap();
    let doc =
        Document::read_binary(&bin.to_binary(bin.root(), &WriteOptions::default()).unwrap(), &ReadOptions::default())
            .unwrap();
    let r = Pipeline::from_data(&doc, doc.root(), o).unwrap();
    assert_eq!(&r, p);
    t
}

#[test]
fn every_step_and_option_round_trips() {
    let f = files();
    let o = load_options(&f);
    let mut seen = [false; 47];
    seen[44] = true; // custom: no text form (see custom_steps_have_no_text_form)
    for i in 0..24 {
        let steps = samples(i, &f);
        for s in &steps {
            seen[variant_index(s)] = true;
            round_trip(&pipeline(vec![s.clone()], &f), &o);
        }
        round_trip(&pipeline(steps, &f), &o);
    }
    assert!(seen.iter().all(|&s| s), "a step variant has no sample");
    assert_eq!(STEP_NAMES.len(), 46);
}

#[test]
fn default_steps_are_empty_objects() {
    let f = files();
    for s in samples(0, &f) {
        let name = s.name().to_string();
        let t = pipeline(vec![s], &f).to_text("".as_ref()).unwrap();
        let required = [
            "orient",
            "rotate",
            "crop",
            "pad_to",
            "resize",
            "set_alpha",
            "multiply_alpha",
            "overlay",
            "convert",
            "transform",
            "resize_by",
            "crop_subpixel",
            "alpha_from_grey",
            "meta",
            "project",
            "convert_profile",
        ];
        if !required.contains(&name.as_str()) {
            assert!(t.contains(&format!("{{\"{name}\": {{}}}}")), "{t}");
        }
    }
}

#[test]
fn floats_are_shortest_and_exact() {
    let mut p = Pipeline::new();
    for v in [0.1f32, 1.0 / 3.0, f32::MAX, f32::MIN_POSITIVE, 1e-45, -0.0, 16777217.0, 0.3] {
        p.steps.push(Step::Sharpen(Sharpen { amount: v, ..Sharpen::default() }));
    }
    p.steps.push(Step::Rotate { degrees: 0.1, transform: Transform::default() });
    let t = round_trip(&p, &LoadOptions::default());
    assert!(
        t.contains("\"amount\": 0.1}") && t.contains("\"degrees\": 0.1}") && t.contains("\"amount\": -0.0}"),
        "{t}"
    );
    assert!(t.contains("\"amount\": 0.33333334}"), "{t}");
}

#[test]
fn custom_steps_and_unrecorded_pictures_have_no_text_form() {
    let mut p = Pipeline::new().then(Step::AutoOrient).then(Step::Custom(CustomStep::new("half", |r, m| Ok((r, m)))));
    assert_eq!(p.to_text("".as_ref()).unwrap_err().to_string(), "steps[1]: custom step \"half\" has no text form");
    let logo = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
    p.steps = vec![Step::Overlay(Box::new(Overlay::new(logo.clone(), Anchor::Top)))];
    assert_eq!(
        p.to_text("".as_ref()).unwrap_err().to_string(),
        "steps[0].overlay.image: this image was not read from a file (record its path in Pipeline::sources)"
    );
    p.sources.image("logo.png", &logo);
    assert!(p.to_text("".as_ref()).unwrap().contains("\"image\": \"logo.png\""));
    // a changed picture is no longer the file's
    let mut changed = logo.clone();
    changed.fill([1.0; 4]);
    p.steps = vec![Step::Overlay(Box::new(Overlay::new(changed, Anchor::Top)))];
    assert!(p.to_text("".as_ref()).is_err());
    let icc = MetaEdit::SetIcc(IccProfile { name: String::new(), data: vec![1, 2, 3] });
    p.steps = vec![Step::Meta(icc)];
    assert_eq!(
        p.to_text("".as_ref()).unwrap_err().to_string(),
        "steps[0].meta.set_icc.file: these bytes were not read from a file (record their path in Pipeline::sources)"
    );
}

#[test]
fn paths_resolve_against_the_base_and_are_written_relative() {
    let f = files();
    // keyed by path, not by text: Windows joins the base and a name with its own separator
    let mut map: HashMap<PathBuf, Vec<u8>> = HashMap::new();
    for (k, v) in &f.map {
        map.insert(format!("/data/job/{k}").into(), v.clone());
    }
    let read = move |p: &Path| map.get(p).cloned().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound));
    let o = LoadOptions { base: "/data/job".into(), files: Some(Arc::new(read)), ..LoadOptions::default() };
    let text = "{\n  \"format\": \"brightkiln_pipeline\",\n  \"version\": 1,\n  \"steps\": [\n    {\"overlay\": {\"image\": \"logo.qoi\", \"mask\": {\"image\": \"pics/mask.qoi\"}}},\n    {\"overlay\": {\"image\": \"logo.qoi\"}}\n  ]\n}\n";
    let p = Pipeline::from_text(text, &o).unwrap();
    assert_eq!(
        p.sources.paths().collect::<Vec<_>>(),
        [Path::new("/data/job/logo.qoi"), Path::new("/data/job/pics/mask.qoi")]
    );
    let (Step::Overlay(a), Step::Overlay(b)) = (&p.steps[0], &p.steps[1]) else { panic!() };
    assert!(a.image.same_storage(&b.image), "one file, one shared picture");
    assert_eq!(p.to_text("/data/job".as_ref()).unwrap(), text);
    let other = p.to_text("/elsewhere".as_ref()).unwrap();
    assert!(other.contains("\"../data/job/logo.qoi\""), "{other}");
    let abs = p.to_text("relative/base".as_ref()).unwrap();
    let whole = Path::new("/data/job").join("logo.qoi"); // not relative to the base: as the system writes it
    assert!(abs.contains(&format!("{:?}", whole.to_str().unwrap())), "{abs}");
}

#[test]
fn layout_breaks_long_values_only() {
    let mut p = Pipeline::new();
    p.steps.push(Step::Pad { left: 1, top: 2, right: 3, bottom: 4, edge: Edge::Wrap });
    p.steps.push(Step::Meta(MetaEdit::SetText { key: "k".repeat(60), value: "v".repeat(60) }));
    let t = p.to_text("".as_ref()).unwrap();
    assert_eq!(
        t,
        format!(
            "{{\n  \"format\": \"brightkiln_pipeline\",\n  \"version\": 1,\n  \"steps\": [\n    {{\"pad\": {{\"left\": 1, \"top\": 2, \"right\": 3, \"bottom\": 4, \"edge\": \"wrap\"}}}},\n    {{\n      \"meta\": {{\n        \"set_text\": {{\n          \"key\": \"{}\",\n          \"value\": \"{}\"\n        }}\n      }}\n    }}\n  ]\n}}\n",
            "k".repeat(60),
            "v".repeat(60)
        )
    );
    assert!(t.lines().all(|l| l.chars().count() <= 100));
}

/// `{"format": ..., "steps": [step]}`.
fn doc(step: &str) -> String {
    format!("{{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": [{step}]}}")
}

fn err(text: &str) -> String {
    Pipeline::from_text(text, &load_options(&files())).unwrap_err().to_string()
}

#[test]
fn reading_errors_name_the_place() {
    let cases: &[(&str, &str)] = &[
        ("[]", "line 1, column 1: expected an object, found an array"),
        ("{\"format\": \"brightkiln_pipeline\", \"version\": 1}", "line 1, column 1: missing key \"steps\""),
        ("{\"format\": \"x\", \"version\": 1, \"steps\": []}", "line 1, column 12: format: expected format \"brightkiln_pipeline\", found \"x\""),
        ("{\"format\": \"brightkiln_pipeline\", \"steps\": []}", "line 1, column 1: missing key \"version\" (this brightkiln reads brightkiln_pipeline versions 1 to 3)"),
        ("{\"format\": \"brightkiln_pipeline\", \"version\": \"1\", \"steps\": []}", "line 1, column 46: version: expected a whole number from 0 to 4294967295, found a string"),
        ("{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": [], \"extra\": 1}", "line 1, column 71: unknown key \"extra\" (known: format, version, steps)"),
        (&doc("\"auto_orient\""), "line 1, column 59: steps[0]: expected a step: an object with one key, the step's name, found a string"),
        (&doc("{\"sharpen\": {}, \"invert\": {}}"), "line 1, column 59: steps[0]: expected a step: an object with one key, the step's name, found an object with 2 keys"),
        (&doc("{\"custom\": {}}"), "line 1, column 59: steps[0]: unknown step \"custom\""),
        (&doc("{\"sharpen\": []}"), "line 1, column 71: steps[0].sharpen: expected an object, found an array"),
        (&doc("{\"sharpen\": {\"amount\": true}}"), "line 1, column 82: steps[0].sharpen.amount: expected a number, found a bool"),
        (&doc("{\"rotate\": {}}"), "line 1, column 70: steps[0].rotate: missing key \"degrees\""),
        (&doc("{\"resize\": {}}"), "line 1, column 70: steps[0].resize: missing size: one of exact, width, height, fit, fill, long_edge, short_edge or scale"),
        (&doc("{\"resize\": {\"width\": 0}}"), "line 1, column 80: steps[0].resize.width: a target size is at least 1 x 1"),
        (&doc("{\"crop\": {\"rect\": [0, 0, 0, 5]}}"), "line 1, column 77: steps[0].crop.rect: the crop region holds no part of the image"),
        (&doc("{\"pad\": {\"left\": 4294967296}}"), "line 1, column 76: steps[0].pad.left: expected a whole number from 0 to 4294967295, found 4294967296"),
        (&doc("{\"pad\": {\"edge\": {\"constant\": [1, 2, 3]}}}"), "line 1, column 89: steps[0].pad.edge.constant: expected an array of 4, found an array"),
        (&doc("{\"pad\": {\"edge\": \"constant\"}}"), "line 1, column 76: steps[0].pad.edge: edge \"constant\" is written as an object: {\"constant\": ...}"),
        (&doc("{\"pad\": {\"edge\": {\"mirror\": 1}}}"), "line 1, column 76: steps[0].pad.edge: edge \"mirror\" is written as a name: \"mirror\""),
        (&doc("{\"median\": {\"radius\": 256}}"), "line 1, column 81: steps[0].median.radius: this filter's radius is at most 255"),
        (&doc("{\"median\": {\"shape\": {\"custom\": [\"#.\", \"#\"]}}}"), "line 1, column 98: steps[0].median.shape.custom[1]: a custom shape's rows are the same length, at least 1"),
        (&doc("{\"median\": {\"shape\": {\"custom\": [\"..\"]}}}"), "line 1, column 80: steps[0].median.shape: a custom shape has at least one cell"),
        (&doc("{\"convolve\": {\"kernel\": {\"width\": 2, \"height\": 2, \"weights\": [1]}}}"), "line 1, column 83: steps[0].convolve.kernel: a kernel has width x height weights"),
        (&doc("{\"convolve\": {\"kernel\": {\"row\": [1], \"col\": [1], \"anchor\": [1, 0]}}}"), "line 1, column 118: steps[0].convolve.kernel.anchor: a kernel's anchor is one of its cells"),
        (&doc("{\"detect_edges\": {\"operator\": \"laplacian\", \"direction\": true}}"), "line 1, column 115: steps[0].detect_edges.direction: the Laplacian has no direction"),
        (&doc("{\"add_noise\": {\"kind\": {\"salt_and_pepper\": {\"density\": 1.5}}}}"), "line 1, column 114: steps[0].add_noise.kind.salt_and_pepper.density: noise amounts are finite and not negative (density 0..=1)"),
        (&doc("{\"levels\": {\"red\": {\"in_black\": 1}}}"), "line 1, column 78: steps[0].levels.red: levels are finite, in_black differs from in_white and gamma is above 0"),
        (&doc("{\"curves\": {\"master\": [[0, 0], [0, 1]]}}"), "line 1, column 81: steps[0].curves.master: a curve has at least two finite points with x strictly increasing"),
        (&doc("{\"posterize\": {\"levels\": 1}}"), "line 1, column 84: steps[0].posterize.levels: posterize levels are 2..=65536"),
        (&doc("{\"auto_levels\": {\"clip\": 0.5}}"), "line 1, column 84: steps[0].auto_levels.clip: the clip share is 0..0.5"),
        (&doc("{\"white_balance\": {\"tint\": 2}}"), "line 1, column 86: steps[0].white_balance.tint: white balance temperatures are 1667..=25000 K and tint -1..=1"),
        (&doc("{\"quantize\": {\"colors\": 2, \"reserve\": [[0,0,0,0],[1,1,1,1],[2,2,2,2]]}}"), "line 1, column 97: steps[0].quantize.reserve: more reserved colours than the palette holds"),
        (&doc("{\"quantize\": {\"dither\": {\"ordered\": {\"size\": 3}}}}"), "line 1, column 104: steps[0].quantize.dither.ordered.size: an ordered dither's size is 2, 4, 8 or 16"),
        (&doc("{\"convert\": {\"format\": {\"mode\": \"indexed\", \"depth\": \"u16\"}}}"), "line 1, column 82: steps[0].convert.format: indexed pixels use 8-bit depth"),
        (&doc("{\"overlay\": {\"image\": \"nope.png\"}}"), "line 1, column 81: steps[0].overlay.image: could not read nope.png: entity not found"),
        (&doc("{\"overlay\": {\"image\": \"p.icc\"}}"), "line 1, column 81: steps[0].overlay.image: could not read p.icc: not an image file of a known format"),
        (&doc("{\"overlay\": {\"image\": \"logo.qoi\", \"opacity\": 2}}"), "line 1, column 104: steps[0].overlay.opacity: opacity is a number in 0..=1"),
        (&doc("{\"overlay\": {\"image\": \"logo.qoi\", \"mask\": {\"image\": \"logo.qoi\", \"channel\": \"alpha\", \"x\": 1}}}"), "line 1, column 148: steps[0].overlay.mask: unknown key \"x\" (known: image, offset, channel)"),
        (&doc("{\"meta\": \"strip\"}"), "line 1, column 68: steps[0].meta: metadata edit \"strip\" is written as an object: {\"strip\": ...}"),
        (&doc("{\"meta\": {\"strip\": [\"exif\", \"exif\"]}}"), "line 1, column 87: steps[0].meta.strip[1]: the group \"exif\" is given twice"),
        (&doc("{\"meta\": {\"set_modified\": \"2026-13-01T00:00:00\"}}"), "line 1, column 85: steps[0].meta.set_modified: expected a time as YYYY-MM-DDTHH:MM:SS (month 1-12, day 1-31, hour 0-23, minute 0-59, second 0-60)"),
        (&doc("{\"meta\": {\"set_icc\": {\"file\": \"none.icc\"}}}"), "line 1, column 89: steps[0].meta.set_icc.file: could not read none.icc: entity not found"),
        (&doc("{\"hsl\": {\"lightness\": 1e39}}"), "line 1, column 81: steps[0].hsl.lightness: out of range for a 32-bit float"),
    ];
    let mut bad = Vec::new();
    for (text, want) in cases {
        let got = err(text);
        if &got != want {
            bad.push(format!("{text}\n  got:  {got}\n  want: {want}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn repeated_keys_are_errors_even_when_the_reader_keeps_them() {
    let text = doc("{\"sharpen\": {\"amount\": 1, \"amount\": 2}}");
    let keep = ReadOptions { duplicates: crate::data::Duplicates::Keep, ..ReadOptions::default() };
    let o = LoadOptions { read: keep, ..LoadOptions::default() };
    assert_eq!(
        Pipeline::from_text(&text, &o).unwrap_err().to_string(),
        "line 1, column 95: steps[0].sharpen: the key \"amount\" is given twice"
    );
    assert_eq!(err(&text), "line 1, column 85: duplicate key \"amount\"");
}

/// Every value the text form refuses is refused by the step itself when it runs: the checks were taken from the
/// operations and must not be stricter.
#[test]
fn refused_values_fail_when_run_too() {
    let fo = FilterOptions::default;
    let ao = AdjustOptions::default;
    let bad = vec![
        Step::Rotate { degrees: f64::NAN, transform: Transform::default() },
        Step::Rotate {
            degrees: 0.0,
            transform: Transform { frame: Frame::Rect(Rect { x: 0, y: 0, w: -1, h: 2 }), ..Default::default() },
        },
        Step::Crop(Region::Rect(Rect { x: 0, y: 0, w: 0, h: 2 })),
        Step::Crop(Region::Aspect { w: 0, h: 1, anchor: Anchor::Centre }),
        Step::PadTo { width: 0, height: 1, anchor: Anchor::Centre, edge: Edge::Clamp },
        Step::Resize { size: Size::Exact(0, 3), only_shrink: false, options: Default::default() },
        Step::Resize { size: Size::LongEdge(0), only_shrink: false, options: Default::default() },
        Step::Resize { size: Size::Scale(0.0), only_shrink: false, options: Default::default() },
        Step::Resize {
            size: Size::Exact(2, 2),
            only_shrink: false,
            options: crate::imaging::resample::Resize { src: Some([0.0, 0.0, 0.0, 1.0]), ..Default::default() },
        },
        Step::GaussianBlur(GaussianBlur { sigma_x: -1.0, ..GaussianBlur::default() }),
        Step::UnsharpMask(UnsharpMask { sigma: -0.5, ..UnsharpMask::default() }),
        Step::Median(Median { radius: 256, ..Median::default() }),
        Step::Median(Median {
            shape: Shape::Custom { width: 2, height: 1, cells: vec![false, false] },
            ..Median::default()
        }),
        Step::Morphology(Morphology { radius: 4097, ..Morphology::default() }),
        Step::AddNoise(AddNoise { kind: NoiseKind::Gaussian { sigma: -1.0 }, ..AddNoise::default() }),
        Step::AddNoise(AddNoise { kind: NoiseKind::SaltAndPepper { density: 1.01 }, ..AddNoise::default() }),
        Step::DetectEdges(EdgeDetect { operator: EdgeOperator::Laplacian, direction: true, ..EdgeDetect::default() }),
        Step::Gamma(Gamma { gamma: 0.0, base: ao() }),
        Step::Levels(Levels { blue: Level { in_black: 0.5, in_white: 0.5, ..Level::default() }, ..Levels::default() }),
        Step::Curves(Curves { red: Curve { points: vec![[0.0, 0.0]] }, ..Curves::default() }),
        Step::Posterize(Posterize { levels: 65537, base: ao() }),
        Step::Hsl(Hsl { saturation: -0.1, ..Hsl::default() }),
        Step::Hsl(Hsl { lightness: 1.1, ..Hsl::default() }),
        Step::Vibrance(Vibrance { amount: -1.5, base: ao() }),
        Step::ColorBalance(ColorBalance { midtones: [0.0, 2.0, 0.0], ..ColorBalance::default() }),
        Step::WhiteBalance(WhiteBalance { temperature: 1000.0, ..WhiteBalance::default() }),
        Step::WhiteBalance(WhiteBalance { gains: Some([1.0, -1.0, 1.0]), ..WhiteBalance::default() }),
        Step::AutoLevels(AutoLevels { clip: -0.1, base: ao() }),
        Step::AutoContrast(AutoLevels { clip: 0.5, base: ao() }),
        Step::Sharpen(Sharpen { amount: f32::INFINITY, base: fo() }),
        Step::Invert(AdjustOptions { dither: Dither::Ordered { size: 3, amount: None }, ..ao() }),
        Step::Invert(AdjustOptions { dither: Dither::Ordered { size: 4, amount: Some(-1.0) }, ..ao() }),
        Step::Quantize(QuantizeOptions { colors: 0, ..QuantizeOptions::default() }),
        Step::Quantize(QuantizeOptions { colors: 1, reserve: vec![[0; 4], [1; 4]], ..QuantizeOptions::default() }),
        Step::Convert { format: PixelFormat::new(Mode::Indexed, Depth::F32), options: ConvertOptions::default() },
        Step::Transform { matrix: Affine { a: f64::NAN, ..Affine::IDENTITY }, transform: Transform::default() },
        Step::Transform { matrix: Affine { f: f64::INFINITY, ..Affine::IDENTITY }, transform: Transform::default() },
        Step::ResizeBy { sx: 0.0, sy: 1.0, options: Default::default() },
        Step::ResizeBy { sx: 1.0, sy: -2.0, options: Default::default() },
        Step::ResizeBy {
            sx: 1.0,
            sy: 1.0,
            options: crate::imaging::resample::Resize { src: Some([0.0, 0.0, 1.0, -1.0]), ..Default::default() },
        },
        Step::CropSubpixel { x: 2e9, y: 0.0, width: 1, height: 1, options: Default::default() },
        Step::CropSubpixel { x: 0.0, y: f64::NAN, width: 2, height: 1, options: Default::default() },
    ];
    let mut img = Raster::new(6, 5, PixelFormat::RGBA8).unwrap();
    img.fill([0.3, 0.5, 0.7, 1.0]);
    let f = files();
    let mut overlays = vec![
        Step::Overlay(Box::new(Overlay {
            composite: Composite { opacity: 1.5, ..Composite::default() },
            ..Overlay::new(f.logo.clone(), Anchor::Centre)
        })),
        Step::Overlay(Box::new(Overlay {
            composite: Composite { luma_weights: [-1.0, 0.0, 0.0], ..Composite::default() },
            ..Overlay::new(f.logo.clone(), Anchor::Centre)
        })),
        Step::Overlay(Box::new(Overlay {
            scale: OverlayScale::Width(0.0),
            ..Overlay::new(f.logo.clone(), Anchor::Centre)
        })),
        Step::Overlay(Box::new(Overlay {
            scale: OverlayScale::Fixed(0, 3),
            ..Overlay::new(f.logo.clone(), Anchor::Centre)
        })),
    ];
    let grey = Raster::new(5, 3, PixelFormat::GREY8).unwrap();
    let mut with_grey_mask = Overlay::new(f.logo.clone(), Anchor::Centre);
    with_grey_mask.composite.mask = Some(Mask { channel: MaskChannel::Alpha, ..Mask::new(grey.clone()) });
    overlays.push(Step::Overlay(Box::new(with_grey_mask)));
    for s in bad.into_iter().chain(overlays) {
        let mut p = Pipeline::new().then(s.clone());
        p.sources.image("logo.qoi", &f.logo);
        p.sources.image("grey.png", &grey);
        assert!(p.to_text("".as_ref()).is_err(), "the text form takes {s:?}");
        assert!(p.apply(&img, &ImageMeta::default(), &Default::default()).is_err(), "the step runs with {s:?}");
    }
}

/// The steps the text form takes with values at the edges of their ranges also run.
#[test]
fn accepted_edge_values_run() {
    let f = files();
    let mut img = Raster::new(6, 5, PixelFormat::RGBA8).unwrap();
    img.fill([0.3, 0.5, 0.7, 1.0]);
    for i in 0..24 {
        for s in samples(i, &f) {
            let heavy = matches!(&s, Step::Median(m) if m.radius > 8)
                || matches!(&s, Step::Morphology(m) if m.radius > 8)
                || matches!(&s, Step::Pad { .. } | Step::PadTo { .. } | Step::Resize { .. } | Step::Rotate { .. });
            // these depend on the image (sizes, formats and palettes) and are checked by the round trips
            if heavy || matches!(&s, Step::Convert { .. } | Step::Crop(_) | Step::AlphaFromGrey { .. }) {
                continue;
            }
            let p = Pipeline::new().then(s.clone());
            assert!(p.apply(&img, &ImageMeta::default(), &Default::default()).is_ok(), "{s:?}");
        }
    }
}

// ---- batch documents ----

use crate::compress::Strategy;
use crate::imaging::batch::{
    AnimationIn, AnimationOut, Batch, Existing, FolderInput, Input, Output, OutputFolder, OutputFormat, Select,
    Template,
};
use crate::imaging::{bmp, gif, jpeg, png, tiff, webp, Format, FrameLayout, Limits, OpenOptions};

fn encoders(i: usize) -> Vec<EncodeOptions> {
    let png_full = png::EncodeOptions {
        depth: pick(&[png::OutputDepth::Auto, png::OutputDepth::Eight, png::OutputDepth::Sixteen], i),
        space: pick(&[None, Some(ColorSpace::Srgb), Some(ColorSpace::Linear)], i),
        dither: dither(i),
        reduce: false,
        filter: pick(
            &[
                png::Filter::None,
                png::Filter::Sub,
                png::Filter::Up,
                png::Filter::Average,
                png::Filter::Paeth,
                png::Filter::Adaptive,
            ],
            i,
        ),
        compression: pick(
            &[
                png::Compression::Fast,
                png::Compression::Default,
                png::Compression::Small,
                png::Compression::Custom {
                    level: 9,
                    strategy: pick(&[Strategy::Default, Strategy::HuffmanOnly, Strategy::Rle], i),
                },
            ],
            i,
        ),
        interlace: true,
        idat_size: i32::MAX as u32,
        keep_unsafe_chunks: true,
        write_color_tag: false,
        default_image: pick(&[png::DefaultImage::Auto, png::DefaultImage::FirstFrame], i),
        frame_layout: pick(&[FrameLayout::AsGiven, FrameLayout::Optimized], i),
    };
    let tiff_full = tiff::EncodeOptions {
        compression: pick(
            &[
                tiff::Compression::Lzw,
                tiff::Compression::Deflate,
                tiff::Compression::None,
                tiff::Compression::PackBits,
                tiff::Compression::Group4,
            ],
            i,
        ),
        deflate_level: pick(&[0, 9, 6], i),
        predictor: None,
        layout: pick(
            &[
                tiff::EncodeLayout::Strips,
                tiff::EncodeLayout::StripRows(1),
                tiff::EncodeLayout::Tiles { width: 16, height: 512 },
            ],
            i,
        ),
        big_endian: true,
        big_tiff: pick(&[tiff::BigTiff::Auto, tiff::BigTiff::Always, tiff::BigTiff::Never], i),
        reduce: false,
        ..tiff::EncodeOptions::default()
    };
    let tiff_jpeg = tiff::EncodeOptions {
        compression: tiff::Compression::Jpeg,
        layout: pick(&[tiff::EncodeLayout::Strips, tiff::EncodeLayout::Tiles { width: 32, height: 64 }], i),
        jpeg: tiff::JpegOptions {
            quality: 1 + (i * 37 % 100) as u8,
            chroma_quality: pick(&[None, Some(40)], i),
            tables: pick(&[None, Some(jpeg::QuantTables { luma: [3; 64], chroma: [200; 64] })], i),
            subsampling: pick(&[jpeg::Subsampling::S444, jpeg::Subsampling::S422, jpeg::Subsampling::S411], i),
            color: pick(
                &[None, Some(jpeg::JpegColor::Rgb), Some(jpeg::JpegColor::Grey), Some(jpeg::JpegColor::Cmyk)],
                i,
            ),
            optimize: i.is_multiple_of(2),
            alpha: pick(&[jpeg::AlphaFill::Ignore, jpeg::AlphaFill::Error, jpeg::AlphaFill::Flatten([1, 2, 3])], i),
        },
        ..tiff::EncodeOptions::default()
    };
    let tiff_pred = tiff::EncodeOptions {
        predictor: Some(pick(&[tiff::Predictor::None, tiff::Predictor::Horizontal, tiff::Predictor::Float], i)),
        ..tiff::EncodeOptions::default()
    };
    let webp_full = webp::EncodeOptions {
        effort: (i % 10) as u8,
        exact: true,
        reduce: false,
        write_icc: false,
        write_exif: i.is_multiple_of(2),
        write_xmp: false,
        frame_layout: pick(&[FrameLayout::Optimized, FrameLayout::AsGiven], i),
        ..webp::EncodeOptions::default()
    };
    let webp_lossy = webp::EncodeOptions {
        exact: i.is_multiple_of(2),
        lossy: Some(webp::LossyOptions {
            quality: pick(&[0.0, 100.0, 37.25, 0.1], i),
            effort: (i % 7) as u8,
            filter_strength: pick(&[0, 100, 33], i),
            strong_filter: false,
            sharpness: (i % 8) as u8,
            auto_filter: true,
            segments: (i % 4) as u8 + 1,
            sns: pick(&[0, 100, 7], i),
            partitions: (i % 4) as u8,
            alpha: webp::AlphaOptions {
                quality: pick(&[0, 100, 55], i),
                filter: pick(&[webp::AlphaFilter::None, webp::AlphaFilter::Fast, webp::AlphaFilter::Best], i),
                effort: (i % 2) as u8,
            },
            target: pick(
                &[webp::Target::None, webp::Target::Size(1), webp::Target::Psnr(37.5), webp::Target::Size(u64::MAX)],
                i,
            ),
            passes: pick(&[1, 10, 6], i),
        }),
        frames: pick(
            &[
                webp::FrameCoding::AsStill,
                webp::FrameCoding::Smaller,
                webp::FrameCoding::Each(vec![webp::FrameKind::Lossy, webp::FrameKind::Lossless]),
                webp::FrameCoding::Each(Vec::new()),
            ],
            i,
        ),
        ..webp::EncodeOptions::default()
    };
    let webp_lossy_default =
        webp::EncodeOptions { lossy: Some(webp::LossyOptions::default()), ..webp::EncodeOptions::default() };
    let jpeg_full = jpeg::EncodeOptions {
        quality: pick(&[1, 100, 37], i),
        chroma_quality: pick(&[None, Some(1), Some(100)], i),
        tables: pick(
            &[
                None,
                Some(jpeg::QuantTables { luma: [1; 64], chroma: [255; 64] }),
                Some(jpeg::QuantTables { luma: std::array::from_fn(|k| k as u8 + 1), chroma: [7; 64] }),
            ],
            i,
        ),
        subsampling: pick(
            &[
                jpeg::Subsampling::S444,
                jpeg::Subsampling::S422,
                jpeg::Subsampling::S420,
                jpeg::Subsampling::S440,
                jpeg::Subsampling::S411,
            ],
            i,
        ),
        color: pick(
            &[
                None,
                Some(jpeg::JpegColor::Grey),
                Some(jpeg::JpegColor::YCbCr),
                Some(jpeg::JpegColor::Rgb),
                Some(jpeg::JpegColor::Cmyk),
                Some(jpeg::JpegColor::Ycck),
            ],
            i,
        ),
        progressive: true,
        optimize: false,
        restart: pick(&[jpeg::Restart::None, jpeg::Restart::Rows(1), jpeg::Restart::Mcus(65535)], i),
        alpha: pick(&[jpeg::AlphaFill::Flatten([0, 128, 255]), jpeg::AlphaFill::Ignore, jpeg::AlphaFill::Error], i),
        write_jfif: false,
        write_icc: false,
        write_exif: i.is_multiple_of(2),
        write_xmp: false,
        write_comments: false,
        write_segments: false,
        precision: pick(&[0, 8, 12], i),
        coding: pick(&[jpeg::Coding::Arithmetic, jpeg::Coding::Huffman], i),
        scans: pick(
            &[
                None,
                jpeg::ScanScript::new(&[
                    jpeg::Scan { components: 0b111, ..Default::default() },
                    jpeg::Scan { components: 0b1, start: 1, end: 63, ..Default::default() },
                    jpeg::Scan { components: 0b10, start: 1, end: 63, high: 0, low: 0 },
                    jpeg::Scan { components: 0b100, start: 1, end: 9, high: 3, low: 2 },
                ])
                .ok(),
            ],
            i,
        ),
        ..jpeg::EncodeOptions::default()
    };
    let jpeg_lossless = jpeg::EncodeOptions {
        lossless: Some(jpeg::Lossless { predictor: 1 + (i % 7) as u8, point_transform: (i % 3) as u8 }),
        precision: pick(&[0, 2, 16], i),
        color: pick(&[None, Some(jpeg::JpegColor::Rgb), Some(jpeg::JpegColor::Cmyk)], i),
        restart: pick(&[jpeg::Restart::None, jpeg::Restart::Rows(2)], i),
        coding: pick(&[jpeg::Coding::Huffman, jpeg::Coding::Arithmetic], i),
        ..jpeg::EncodeOptions::default()
    };
    let gif_full = gif::EncodeOptions {
        quantize: QuantizeOptions { colors: 17, dither: dither(i), ..QuantizeOptions::default() },
        tables: pick(&[gif::Tables::Auto, gif::Tables::Global, gif::Tables::Local], i),
        interlace: true,
    };
    vec![
        EncodeOptions::Pnm,
        EncodeOptions::Pfm,
        EncodeOptions::Qoi,
        EncodeOptions::Png(Default::default()),
        EncodeOptions::Png(png_full),
        EncodeOptions::Jpeg(Default::default()),
        EncodeOptions::Jpeg(jpeg_full),
        EncodeOptions::Jpeg(jpeg_lossless),
        EncodeOptions::Bmp(bmp::EncodeOptions {
            bits: pick(&[bmp::BmpBits::Auto, bmp::BmpBits::Palette, bmp::BmpBits::Rgb, bmp::BmpBits::Rgba], i),
        }),
        EncodeOptions::Tiff(Default::default()),
        EncodeOptions::Tiff(tiff_full),
        EncodeOptions::Tiff(tiff_pred),
        EncodeOptions::Tiff(tiff_jpeg),
        EncodeOptions::WebP(Default::default()),
        EncodeOptions::WebP(webp_full),
        EncodeOptions::WebP(webp_lossy),
        EncodeOptions::WebP(webp_lossy_default),
        EncodeOptions::Gif(Default::default()),
        EncodeOptions::Gif(gif_full),
    ]
}

fn batch_sample(i: usize, f: &Files) -> Batch {
    let enc = encoders(i);
    let formats = [
        OutputFormat::default(),
        OutputFormat::Fixed(pick(&enc, i)),
        OutputFormat::SameAsInput { options: enc.clone(), fallback: pick(&enc, i + 1) },
        OutputFormat::ByInput {
            map: vec![
                (Format::Jpeg, pick(&enc, i)),
                (Format::Png, EncodeOptions::Qoi),
                (Format::Gif, pick(&enc, i + 3)),
            ],
            fallback: EncodeOptions::Png(Default::default()),
        },
        OutputFormat::ByInput { map: Vec::new(), fallback: EncodeOptions::Qoi },
    ];
    let select = [
        Select::Detected,
        Select::All,
        Select::Extensions(vec!["jpg".into(), "PNG".into()]),
        Select::Extensions(Vec::new()),
    ];
    let output = if i.is_multiple_of(3) {
        Output::Memory
    } else {
        Output::Folder(OutputFolder {
            path: "out/thumbs".into(),
            template: Template::parse(pick(
                &["{stem}.{ext}", "{dir}/{stem}_{index:4}_{frame}.{ext}", "x/{{a}}{name}"],
                i,
            ))
            .unwrap(),
            keep_structure: i.is_multiple_of(2),
        })
    };
    let mut b = Batch::new(pipeline(samples(i, f), f), output);
    b.inputs = vec![
        Input::File("a.jpg".into()),
        Input::Files(vec!["/abs/b.png".into(), "c d/é.gif".into()]),
        Input::Folder(FolderInput::new("photos")),
        Input::Folder(FolderInput {
            path: "more".into(),
            recursive: false,
            select: pick(&select, i),
            hidden: true,
            links: true,
        }),
    ];
    if i == 0 {
        b.inputs.clear();
    }
    b.format = pick(&formats, i);
    b.existing = pick(&[Existing::Error, Existing::Skip, Existing::Replace, Existing::SkipUpToDate], i);
    b.animation_in = pick(&[AnimationIn::Keep, AnimationIn::FirstFrame], i);
    b.animation_out = pick(&[AnimationOut::FirstFrame, AnimationOut::Error, AnimationOut::Frames], i);
    if i > 0 {
        b.open = OpenOptions {
            limits: Limits {
                max_width: 9,
                max_height: 1,
                max_pixels: u64::MAX,
                max_chunk: 0,
                max_metadata: 7,
                max_frames: 2,
                max_animation_bytes: 3,
            },
            keep_metadata: false,
            strict: true,
            allow_partial: true,
            expand_palette: true,
            max_file_bytes: 1 << 40,
            page: 3,
            ..OpenOptions::default()
        };
    }
    b
}

fn batch_round_trip(b: &Batch, o: &LoadOptions) -> String {
    let t = b.to_text("".as_ref()).unwrap_or_else(|e| panic!("writing batch {i}: {e}", i = 0));
    let c = Batch::from_text(&t, o).unwrap_or_else(|e| panic!("reading {t}: {e}"));
    assert_eq!(&c, b, "{t}");
    assert_eq!(c.to_text("".as_ref()).unwrap(), t);
    let bin = b.to_data("".as_ref()).unwrap();
    let doc =
        Document::read_binary(&bin.to_binary(bin.root(), &WriteOptions::default()).unwrap(), &ReadOptions::default())
            .unwrap();
    assert_eq!(&Batch::from_data(&doc, doc.root(), o).unwrap(), b);
    t
}

#[test]
fn every_batch_option_round_trips() {
    let f = files();
    let o = load_options(&f);
    for i in 0..24 {
        let mut b = batch_sample(i, &f);
        // the open options decode the pictures the steps name: the samples' limits would refuse them
        b.open.limits = Limits::default();
        b.open.max_file_bytes = OpenOptions::default().max_file_bytes;
        batch_round_trip(&b, &o);
        for e in encoders(i) {
            b.format = OutputFormat::Fixed(e);
            batch_round_trip(&b, &o);
        }
    }
    // a strict open section is read before the steps' pictures are decoded
    let b = batch_sample(1, &f);
    let e = Batch::from_text(&b.to_text("".as_ref()).unwrap(), &o).unwrap_err();
    assert!(e.message.contains("could not read logo.qoi") && e.path.starts_with("steps["), "{e}");
}

#[test]
fn the_default_batch_document() {
    let b = Batch::new(Pipeline::new(), Output::Memory);
    let t = b.to_text("".as_ref()).unwrap();
    assert_eq!(
        t,
        "{\n  \"format\": \"brightkiln_batch\",\n  \"version\": 1,\n  \"steps\": [],\n  \"output\": \"memory\"\n}\n"
    );
    assert_eq!(Batch::from_text(&t, &LoadOptions::default()).unwrap(), b);
}

fn batch_err(text: &str) -> String {
    Batch::from_text(text, &load_options(&files())).unwrap_err().to_string()
}

#[test]
fn batch_errors_name_the_place() {
    let head = "{\"format\": \"brightkiln_batch\", \"version\": 1, \"steps\": [], ";
    let cases: Vec<(String, &str)> = vec![
        (format!("{head}\"output\": \"memory\", \"format_output\": 1}}"), "line 1, column 96: unknown key \"format_output\" (known: format, version, inputs, steps, output, output_format, existing, animation_in, animation_out, open)"),
        (format!("{head}\"output\": \"disk\"}}"), "line 1, column 69: output: unknown output \"disk\" (expected memory or folder)"),
        (format!("{head}\"output\": {{\"folder\": {{}}}}}}"), "line 1, column 80: output.folder: missing key \"path\""),
        (format!("{head}\"output\": {{\"folder\": {{\"path\": \"o\", \"template\": \"{{stem}}.{{colour}}\"}}}}}}"), "line 1, column 106: output.folder.template: column 8 of the template: unknown field {colour}"),
        (format!("{head}\"output\": {{\"folder\": {{\"path\": \"\"}}}}}}"), "line 1, column 89: output.folder.path: a path is not empty"),
        (format!("{head}\"output\": \"memory\", \"inputs\": [\"a.jpg\"]}}"), "line 1, column 90: inputs[0]: expected input (an object with one key: file, files or folder), found a string"),
        (format!("{head}\"output\": \"memory\", \"inputs\": [{{\"folder\": {{\"path\": \"p\", \"select\": \"png\"}}}}]}}"), "line 1, column 125: inputs[0].folder.select: unknown selection \"png\" (expected detected, all or extensions)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": \"png\"}}"), "line 1, column 96: output_format: expected output format rule (an object with one key: fixed, same_as_input or by_input), found a string"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": \"heic\"}}}}"), "line 1, column 106: output_format.fixed: unknown output format \"heic\" (expected pnm, pfm, qoi, png, jpeg, bmp, tiff, webp or gif)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"jpeg\": {{\"quality\": 0}}}}}}}}"), "line 1, column 115: output_format.fixed.jpeg: JPEG quality 0 is not 1 to 100"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"jpeg\": {{\"tables\": {{\"luma\": [1], \"chroma\": []}}}}}}}}}}"), "line 1, column 135: output_format.fixed.jpeg.tables.luma: expected an array of 64, found an array"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"jpeg\": {{\"restart\": {{\"rows\": 0}}}}}}}}}}"), "line 1, column 115: output_format.fixed.jpeg: a JPEG restart interval of 0 is not allowed (Restart::None has none)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"jpeg\": {{\"subsampling\": \"4:2:1\"}}}}}}}}"), "line 1, column 131: output_format.fixed.jpeg.subsampling: unknown JPEG chroma subsampling \"4:2:1\" (expected 4:4:4, 4:2:2, 4:2:0, 4:4:0 or 4:1:1)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"jpeg\": {{\"alpha\": {{\"flatten\": [1, 2]}}}}}}}}}}"), "line 1, column 137: output_format.fixed.jpeg.alpha.flatten: expected an array of 3, found an array"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"effort\": 10}}}}}}}}"), "line 1, column 126: output_format.fixed.webp.effort: WebP effort 10 is not 0 to 9"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"quality\": 101}}}}}}}}}}"), "line 1, column 137: output_format.fixed.webp.lossy.quality: lossy WebP quality 101 is not 0 to 100"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"effort\": 7, \"segments\": 0}}}}}}}}}}"), "line 1, column 136: output_format.fixed.webp.lossy.effort: lossy WebP effort 7 is not 0 to 6"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"alpha\": {{\"filter\": \"slow\"}}}}}}}}}}}}"), "line 1, column 146: output_format.fixed.webp.lossy.alpha.filter: unknown WebP alpha filter \"slow\" (expected none, fast or best)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"alpha\": {{\"effort\": 2}}}}}}}}}}}}"), "line 1, column 146: output_format.fixed.webp.lossy.alpha.effort: lossy WebP alpha effort 2 is not 0 or 1"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"partitions\": 4, \"tokens\": 1}}}}}}}}}}"), "line 1, column 140: output_format.fixed.webp.lossy.partitions: lossy WebP partitions 4 is not 0 to 3"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"target\": {{\"psnr\": 100}}}}}}}}}}}}"), "line 1, column 136: output_format.fixed.webp.lossy.target: lossy WebP target PSNR 100 is not 1 to 99 dB"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"target\": {{\"bytes\": 9}}}}}}}}}}}}"), "line 1, column 136: output_format.fixed.webp.lossy.target: unknown WebP target \"bytes\" (expected none, size or psnr)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"lossy\": {{\"passes\": 0}}}}}}}}}}"), "line 1, column 136: output_format.fixed.webp.lossy.passes: lossy WebP passes 0 is not 1 to 10"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"webp\": {{\"frames\": {{\"each\": [\"lossless\", \"vp8\"]}}}}}}}}}}"), "line 1, column 148: output_format.fixed.webp.frames.each[1]: unknown WebP frame kind \"vp8\" (expected lossless or lossy)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"tiff\": {{\"compression\": \"old_jpeg\"}}}}}}}}"), "line 1, column 115: output_format.fixed.tiff: TIFF compression 6 cannot be written (none, PackBits, LZW, Deflate, Group 4 and JPEG can)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"tiff\": {{\"compression\": \"jpeg\", \"jpeg\": {{\"color\": \"ycck\"}}}}}}}}}}"), "line 1, column 115: output_format.fixed.tiff: TIFF JPEG data cannot be stored as YCCK (use CMYK)"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"tiff\": {{\"jpeg\": {{\"quality\": 0}}}}}}}}}}"), "line 1, column 124: output_format.fixed.tiff.jpeg: JPEG quality 0 is not 1 to 100"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"fixed\": {{\"png\": {{\"compression\": {{\"custom\": {{\"level\": 10, \"strategy\": \"rle\"}}}}}}}}}}}}"), "line 1, column 151: output_format.fixed.png.compression.custom.level: the level must be 0 to 9"),
        (format!("{head}\"output\": \"memory\", \"output_format\": {{\"by_input\": {{\"map\": {{\"heic\": \"png\"}}}}}}}}"), "line 1, column 126: output_format.by_input.map: unknown format \"heic\" (expected pnm, png, jpeg, bmp, tiff, qoi, webp, gif or psd)"),
        (format!("{head}\"output\": \"memory\", \"existing\": \"overwrite\"}}"), "line 1, column 91: existing: unknown existing-file rule \"overwrite\" (expected error, skip, replace or skip_up_to_date)"),
        (format!("{head}\"output\": \"memory\", \"open\": {{\"threads\": 4}}}}"), "line 1, column 99: open: unknown key \"threads\" (known: limits, keep_metadata, strict, allow_partial, expand_palette, max_file_bytes, page)"),
        ("{\"format\": \"brightkiln_batch\", \"version\": 1, \"output\": \"memory\"}".into(), "line 1, column 1: missing key \"steps\""),
        ("{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": []}".into(), "line 1, column 12: format: expected format \"brightkiln_batch\", found \"brightkiln_pipeline\""),
    ];
    let mut bad = Vec::new();
    for (text, want) in &cases {
        let got = batch_err(text);
        if &got != want {
            bad.push(format!("{text}\n  got:  {got}\n  want: {want}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn batches_held_in_memory_have_no_text_form() {
    let mut b = Batch::new(Pipeline::new(), Output::Memory);
    b.inputs.push(Input::File("a.png".into()));
    b.inputs.push(Input::Bytes { name: "beach.qoi".into(), bytes: vec![1] });
    assert_eq!(
        b.to_text("".as_ref()).unwrap_err().to_string(),
        "inputs[1]: an input of bytes (\"beach.qoi\") has no text form"
    );
    b.inputs[1] = Input::Image {
        name: "a.png".into(),
        raster: Raster::new(1, 1, PixelFormat::RGB8).unwrap(),
        meta: ImageMeta::default(),
    };
    assert_eq!(
        b.to_text("".as_ref()).unwrap_err().to_string(),
        "inputs[1]: an image in memory (\"a.png\") has no text form"
    );
    b.inputs.truncate(1);
    b.output = Output::Sink(Arc::new(|_, _| Ok(())));
    assert_eq!(b.to_text("".as_ref()).unwrap_err().to_string(), "output: a sink output has no text form");
    b.output = Output::Memory;
    b.format = OutputFormat::ByInput {
        map: vec![(Format::Png, EncodeOptions::Qoi), (Format::Png, EncodeOptions::Pnm)],
        fallback: EncodeOptions::Qoi,
    };
    assert_eq!(
        b.to_text("".as_ref()).unwrap_err().to_string(),
        "output_format.by_input.map: the format \"png\" is given twice"
    );
    b.format = OutputFormat::Fixed(EncodeOptions::Tiff(tiff::EncodeOptions {
        compression: tiff::Compression::OldJpeg,
        ..Default::default()
    }));
    assert_eq!(
        b.to_text("".as_ref()).unwrap_err().to_string(),
        "output_format.fixed.tiff: TIFF compression 6 cannot be written (none, PackBits, LZW, Deflate, Group 4 and \
         JPEG can)"
    );
    b.format = OutputFormat::Fixed(EncodeOptions::Tiff(tiff::EncodeOptions {
        compression: tiff::Compression::Jpeg,
        jpeg: tiff::JpegOptions { subsampling: jpeg::Subsampling::S440, ..Default::default() },
        ..Default::default()
    }));
    assert_eq!(
        b.to_text("".as_ref()).unwrap_err().to_string(),
        "output_format.fixed.tiff: TIFF JPEG data cannot have 4:4:0 chroma (TIFF's vertical subsampling is never \
         above the horizontal)"
    );
    // the JPEG options are written only when they are not the defaults
    let mut jpeg_tiff = |jpeg| {
        b.format = OutputFormat::Fixed(EncodeOptions::Tiff(tiff::EncodeOptions {
            compression: tiff::Compression::Jpeg,
            jpeg,
            ..Default::default()
        }));
        b.to_text("".as_ref()).unwrap()
    };
    let t = jpeg_tiff(tiff::JpegOptions::default());
    assert!(t.contains("\"compression\": \"jpeg\"") && !t.contains("\"jpeg\": {"), "{t}");
    let t = jpeg_tiff(tiff::JpegOptions { quality: 90, ..Default::default() });
    assert!(t.contains("\"jpeg\": {\"quality\": 90}"), "{t}");
}

#[test]
fn relative_paths_by_their_parts() {
    use super::io::relative;
    let r = |p: &str, b: &str| relative(Path::new(p), Path::new(b)).map(|v| v.to_str().unwrap().to_string());
    assert_eq!(r("/a/b/c.png", "/a/b").as_deref(), Some("c.png"));
    assert_eq!(r("/a/x/c.png", "/a/b/d").as_deref(), Some("../../x/c.png"));
    assert_eq!(r("/a/b", "/a/b").as_deref(), Some("."));
    assert_eq!(r("/a/./b/c", "/a/b/").as_deref(), Some("c"));
    assert_eq!(r("a/c", "b").as_deref(), Some("../a/c"));
    assert_eq!(r("/x", "/").as_deref(), Some("x"));
    assert_eq!(r("/a", "").as_deref(), None);
    assert_eq!(r("a", "/b").as_deref(), None);
    assert_eq!(r("/a/c", "/a/../b").as_deref(), None);
}

// ---- steps added for the C and Python APIs ----

/// Each new step does what its operation does by hand.
#[test]
fn new_steps_are_their_operations() {
    use crate::imaging::{adjust, resample};
    let f = files();
    let mut img = Raster::new(9, 7, PixelFormat::RGBA8).unwrap();
    for y in 0..7 {
        for x in 0..9 {
            img.set_pixel(x, y, [x as f32 / 9.0, y as f32 / 7.0, 0.5, (x + y) as f32 / 16.0]);
        }
    }
    let run = |s: Step| Pipeline::new().then(s).apply(&img, &ImageMeta::default(), &Default::default()).unwrap().raster;
    let m = Affine::rotate(20.0).then(&Affine::scale(1.5, 0.75));
    let t = Transform { sampler: Sampler::Bilinear, ..Transform::default() };
    assert_eq!(run(Step::Transform { matrix: m, transform: t.clone() }), resample::transform(&img, &m, &t).unwrap());
    let o = resample::Resize { sampler: Sampler::Mitchell, ..Default::default() };
    assert_eq!(
        run(Step::ResizeBy { sx: 0.5, sy: 1.25, options: o.clone() }),
        resample::resize_by(&img, 0.5, 1.25, &o).unwrap()
    );
    assert_eq!(
        run(Step::CropSubpixel { x: 1.5, y: 0.25, width: 4, height: 3, options: o.clone() }),
        resample::crop_subpixel(&img, 1.5, 0.25, 4, 3, &o).unwrap()
    );
    assert_eq!(run(Step::AlphaToGrey), adjust::alpha_to_grey(&img).unwrap());
    let mut grey = Raster::new(9, 7, PixelFormat::GREY8).unwrap();
    grey.fill([0.25, 0.25, 0.25, 1.0]);
    let b = AdjustOptions::default();
    assert_eq!(
        run(Step::AlphaFromGrey { grey: grey.clone(), base: b.clone() }),
        adjust::alpha_from_grey(&img, &grey, &b).unwrap()
    );
    let q = Projective::quad([0.0, 0.0, 9.0, 7.0], [[2.0, 0.0], [8.0, 1.0], [9.0, 7.0], [0.0, 6.0]]).unwrap();
    assert_eq!(run(Step::Project { matrix: q, transform: t.clone() }), resample::project(&img, &q, &t).unwrap());
    let _ = f;
}

/// A pipeline holding a `convert_profile` step is written as version 3 (0.34); built-in profiles by name, others
/// as the files they were read from; a file that is not a profile brightkiln applies is an error where it is named.
#[test]
fn profile_steps_mark_version_3() {
    let f = files();
    let mut p = Pipeline::new().then(Step::Project { matrix: Projective::IDENTITY, transform: Transform::default() });
    p.steps.push(Step::ConvertProfile(ProfileConversion::to(Profile::display_p3())));
    let t = p.to_text("".as_ref()).unwrap();
    assert!(t.contains("\"version\": 3") && t.contains("{\"convert_profile\": {\"to\": \"display_p3\"}}"), "{t}");
    assert_eq!(Pipeline::from_text(&t, &LoadOptions::default()).unwrap(), p);
    let wide = Profile::parse(&f.wide).unwrap();
    let q = pipeline(
        vec![Step::ConvertProfile(ProfileConversion { source: Some(wide), ..ProfileConversion::to(Profile::srgb()) })],
        &f,
    );
    let t = q.to_text("".as_ref()).unwrap();
    assert!(t.contains("\"source\": {\"file\": \"w.icc\"}"), "{t}");
    let o = load_options(&f);
    for (bad, msg) in [
        (r#"{"convert_profile": {"to": {"file": "p.icc"}}}"#, "ICC profile: "),
        (r#"{"convert_profile": {"to": "adobe"}}"#, "unknown colour profile \"adobe\""),
        (r#"{"convert_profile": {}}"#, "missing key \"to\""),
    ] {
        let e = Step::from_text(bad, &o, &mut Sources::default()).unwrap_err();
        assert!(e.to_string().contains(msg), "{bad}: {e}");
    }
    // Without a file recorded, a profile not built in is written inline.
    let lone = Pipeline::new().then(Step::ConvertProfile(ProfileConversion::to(Profile::parse(&f.wide).unwrap())));
    let t = lone.to_text("".as_ref()).unwrap();
    let flat: String = t.split_whitespace().collect();
    assert!(flat.contains("{\"to\":{\"icc\":\""), "{t}");
    assert_eq!(Pipeline::from_text(&t, &LoadOptions::default()).unwrap(), lone);
}

/// A pipeline (or batch) holding a `project` step is written as version 2, others as version 1; a newer version
/// is refused as made by a newer brightkiln. A quad is read and written back as its matrix.
#[test]
fn project_steps_mark_the_version() {
    let q = Projective::quad([0.0, 0.0, 4.0, 2.0], [[1.0, 0.0], [3.0, 0.0], [4.0, 2.0], [0.0, 2.0]]).unwrap();
    let mut p = Pipeline::new().then(Step::Invert(AdjustOptions::default()));
    let one = p.to_text("".as_ref()).unwrap();
    assert!(one.contains("\"version\": 1"), "{one}");
    p.steps.push(Step::Project { matrix: q, transform: Transform::default() });
    let two = p.to_text("".as_ref()).unwrap();
    assert!(two.contains("\"version\": 2"), "{two}");
    assert_eq!(Pipeline::from_text(&two, &LoadOptions::default()).unwrap(), p);
    // a version 2 document of version 1 steps reads too
    let p1 = Pipeline::from_text(&one.replace("\"version\": 1", "\"version\": 2"), &LoadOptions::default()).unwrap();
    assert_eq!(p1.steps.len(), 1);
    let e = Pipeline::from_text(&one.replace("\"version\": 1", "\"version\": 4"), &LoadOptions::default()).unwrap_err();
    assert!(e.to_string().contains("version 4 (made by a newer brightkiln? this one reads versions 1 to 3)"), "{e}");
    let b = crate::imaging::batch::Batch::new(p.clone(), crate::imaging::batch::Output::Memory);
    assert!(b.to_text("".as_ref()).unwrap().contains("\"version\": 2"));
    let text = r#"{"project": {"quad": {"rect": [0, 0, 4, 2], "to": [[1, 0], [3, 0], [4, 2], [0, 2]]}}}"#;
    let s = Step::from_text(text, &LoadOptions::default(), &mut Sources::default()).unwrap();
    assert_eq!(s, Step::Project { matrix: q, transform: Transform::default() });
    let t = s.to_text("".as_ref(), &Sources::default()).unwrap();
    assert!(t.starts_with(r#"{"project": {"matrix": ["#), "{t}");
    assert_eq!(Step::from_text(&t, &LoadOptions::default(), &mut Sources::default()).unwrap(), s);
    for (bad, msg) in [
        (r#"{"project": {}}"#, "matrix"),
        (r#"{"project": {"quad": {"rect": [0, 0, 1, 1], "to": [[0, 0], [1, 1], [1, 0], [0, 1]]}}}"#, "folds"),
        (r#"{"project": {"quad": {"rect": [0, 0, 1, 1], "to": [[0, 0], [1, 0], [2, 0], [0, 1]]}}}"#, "one line"),
        (r#"{"project": {"quad": {"rect": [0, 0, 0, 1], "to": [[0, 0], [1, 0], [1, 1], [0, 1]]}}}"#, "rectangle"),
        (r#"{"project": {"matrix": [1, 0, 0, 0, 1, 0, 0, 0]}}"#, "9"),
        (r#"{"project": {"matrix": [1, 0, 0, 0, 1, 0, 0, 0, 1], "quad": {}}}"#, "matrix"),
    ] {
        let e = Step::from_text(bad, &LoadOptions::default(), &mut Sources::default()).unwrap_err();
        assert!(e.to_string().contains(msg), "{bad}: {e}");
    }
}

/// `"moves"` give the map `Affine::then` gives, and are written back as its matrix.
#[test]
fn transform_moves_are_combined_in_order() {
    let text = r#"{"transform": {"moves": [{"rotate": 30}, {"translate": [4, -1.5]}, {"scale": [2, 0.5]},
        {"rotate_about": [-12.5, 3, 4]}, {"shear": [0.1, 0]}, {"flip_h": 10}, {"flip_v": 6}], "sampler": "bilinear"}}"#;
    let s = Step::from_text(text, &LoadOptions::default(), &mut Sources::default()).unwrap();
    let want = Affine::rotate(30.0)
        .then(&Affine::translate(4.0, -1.5))
        .then(&Affine::scale(2.0, 0.5))
        .then(&Affine::rotate_about(-12.5, 3.0, 4.0))
        .then(&Affine::shear(0.1, 0.0))
        .then(&Affine::flip_h(10.0))
        .then(&Affine::flip_v(6.0));
    let Step::Transform { matrix, .. } = &s else { panic!("{s:?}") };
    assert_eq!(*matrix, want);
    // the matrix keeps every bit through its text
    let t = s.to_text("".as_ref(), &Sources::default()).unwrap();
    assert!(t.starts_with(r#"{"transform": {"matrix": ["#) && t.ends_with(r#""sampler": "bilinear"}}"#), "{t}");
    let back = Step::from_text(&t, &LoadOptions::default(), &mut Sources::default()).unwrap();
    let Step::Transform { matrix: m2, .. } = &back else { panic!() };
    for (a, b) in [(m2.a, want.a), (m2.b, want.b), (m2.c, want.c), (m2.d, want.d), (m2.e, want.e), (m2.f, want.f)] {
        assert_eq!(a.to_bits(), b.to_bits(), "{t}");
    }
    // turns that are not multiples of 90 degrees, one at a time
    for deg in [0.1, 1.0 / 3.0, 33.333333333333336, -179.99, 1e-7] {
        let s = Step::Transform { matrix: Affine::rotate(deg), transform: Transform::default() };
        let t = s.to_text("".as_ref(), &Sources::default()).unwrap();
        assert_eq!(Step::from_text(&t, &LoadOptions::default(), &mut Sources::default()).unwrap(), s, "{t}");
    }
    for (bad, msg) in [
        (r#"{"transform": {}}"#, "matrix"),
        (r#"{"transform": {"matrix": [1, 0, 0, 0, 1, 0], "moves": []}}"#, "matrix"),
        (r#"{"transform": {"moves": [{"spin": 3}]}}"#, "unknown move \"spin\""),
        (r#"{"transform": {"moves": ["rotate"]}}"#, "move"),
        (r#"{"transform": {"matrix": [1, 0, 0, 0, 1]}}"#, "an array of 6"),
        (r#"{"transform": {"moves": [{"scale": [1e300, 1]}, {"scale": [1e300, 1]}]}}"#, "the transform must be finite"),
    ] {
        let e = Step::from_text(bad, &LoadOptions::default(), &mut Sources::default()).unwrap_err().to_string();
        assert!(e.contains(msg), "{bad}: {e}");
    }
}

/// One step's text: pictures from the sources first, recorded when read; written by their recorded paths.
#[test]
fn one_step_text_uses_sources() {
    let f = files();
    let o = load_options(&f);
    let mut src = Sources::default();
    let s = Step::from_text(r#"{"alpha_from_grey": {"grey": "pics/mask.qoi"}}"#, &o, &mut src).unwrap();
    assert_eq!(s, Step::AlphaFromGrey { grey: f.mask.clone(), base: AdjustOptions::default() });
    assert_eq!(src.len(), 1);
    assert_eq!(s.to_text("".as_ref(), &src).unwrap(), r#"{"alpha_from_grey": {"grey": "pics/mask.qoi"}}"#);
    // a name already in the sources is never read
    let mut grey = Raster::new(2, 2, PixelFormat::GREY8).unwrap();
    grey.fill([1.0; 4]);
    let mut mine = Sources::default();
    mine.image("pics/mask.qoi", &grey);
    let s = Step::from_text(r#"{"alpha_from_grey": {"grey": "pics/mask.qoi"}}"#, &o, &mut mine).unwrap();
    assert_eq!(s, Step::AlphaFromGrey { grey: grey.clone(), base: AdjustOptions::default() });
    // a picture with no recorded path cannot be written
    let e = s.to_text("".as_ref(), &Sources::default()).unwrap_err().to_string();
    assert!(e.contains("was not read from a file"), "{e}");
    let e = Step::Custom(CustomStep::new("x", |r, m| Ok((r, m)))).to_text("".as_ref(), &src).unwrap_err();
    assert!(e.to_string().contains("no text form"), "{e}");
    let e = Step::from_text(r#"{"blur": {}}"#, &o, &mut src).unwrap_err().to_string();
    assert!(e.contains("unknown step \"blur\""), "{e}");
    // every step written alone reads back as itself
    for i in 0..6 {
        for st in samples(i, &f) {
            let p = pipeline(vec![], &f);
            let t = st.to_text("".as_ref(), &p.sources).unwrap_or_else(|e| panic!("{st:?}: {e}"));
            let mut s2 = p.sources.clone();
            assert_eq!(Step::from_text(&t, &o, &mut s2).unwrap(), st, "{t}");
            assert!(!t.contains('\n'), "{t}");
        }
    }
}

/// Cancelling stops a convert or quantize step part way (the crate-private runner paths), and a run without a
/// flag gives the same bytes as the operations.
#[test]
fn convert_and_quantize_steps_stop_when_cancelled() {
    use std::sync::atomic::AtomicBool;
    let mut img = Raster::new(300, 300, PixelFormat::RGBA8).unwrap();
    for y in 0..300 {
        for x in 0..300 {
            img.set_pixel(x, y, [x as f32 / 300.0, y as f32 / 300.0, ((x * y) % 7) as f32 / 7.0, 1.0]);
        }
    }
    let q = QuantizeOptions { colors: 16, ..QuantizeOptions::default() };
    let co = ConvertOptions {
        dither: Dither::Diffusion { kernel: DiffusionKernel::FloydSteinberg, serpentine: true },
        palette: Some(vec![[0, 0, 0, 255], [255, 255, 255, 255]]),
        ..ConvertOptions::default()
    };
    let ix = PixelFormat::new(Mode::Indexed, Depth::U8);
    let steps = [Step::Quantize(q.clone()), Step::Convert { format: ix, options: co.clone() }];
    let want = [img.to_indexed(&q).unwrap(), img.convert(ix, &co).unwrap()];
    let flag = Arc::new(AtomicBool::new(false));
    for (s, w) in steps.iter().zip(&want) {
        let run = |o: &ApplyOptions| crate::imaging::batch::step::run(s, img.clone(), ImageMeta::default(), o);
        let o = ApplyOptions { cancel: Some(flag.clone()), threads: 2, ..Default::default() };
        assert_eq!(&run(&o).unwrap().0, w);
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(run(&o).unwrap_err().kind, crate::imaging::ErrorKind::Cancelled, "{s:?}");
        flag.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

// ---- run options, apply options and the report document ----

#[test]
fn run_and_apply_options_round_trip() {
    use crate::imaging::batch::{DryRun, RunOptions};
    for t in [
        "{}",
        r#"{"in_flight": 3}"#,
        r#"{"max_in_flight_bytes": 1048576, "stop_on_error": true, "dry_run": "process"}"#,
        r#"{"dry_run": "plan"}"#,
    ] {
        let o = RunOptions::from_text(t).unwrap();
        assert_eq!(o.to_text().unwrap(), t);
    }
    let o = RunOptions::from_text(r#"{"dry_run": "off", "in_flight": 0}"#).unwrap();
    assert_eq!((o.dry_run, o.to_text().unwrap()), (DryRun::Off, "{}".to_string()));
    for (bad, msg) in [
        (r#"{"threads": 1}"#, "unknown key \"threads\""),
        (r#"{"dry_run": true}"#, "dry run"),
        (r#"{"in_flight": 1.5}"#, "whole number"),
    ] {
        let e = RunOptions::from_text(bad).unwrap_err().to_string();
        assert!(e.contains(msg), "{bad}: {e}");
    }
    let t =
        r#"{"limits": {"max_frames": 9}, "compose": {"format": {"mode": "rgba", "depth": "u16"}, "over": "libwebp"}}"#;
    let a = ApplyOptions::from_text(t).unwrap();
    assert_eq!(a.limits.max_frames, 9);
    assert_eq!(a.compose.unwrap().format, PixelFormat::RGBA16);
    assert_eq!(a.to_text().unwrap(), t);
    assert_eq!(ApplyOptions::default().to_text().unwrap(), "{}");
    assert!(ApplyOptions::from_text(r#"{"compose": {"over": "fast"}}"#).is_err());
}

#[test]
fn the_report_document() {
    use crate::imaging::batch::{Input, Output, Report};
    use crate::imaging::ErrorKind;
    let dir = std::env::temp_dir().join(format!("bk_report_doc_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("in")).unwrap();
    let img = Raster::new(4, 3, PixelFormat::RGBA8).unwrap();
    std::fs::write(dir.join("in/a.qoi"), imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::Qoi).unwrap())
        .unwrap();
    std::fs::write(dir.join("in/b.qoi"), b"not a picture").unwrap();
    let mut b = Batch::new(Pipeline::new(), Output::Memory);
    b.inputs.push(Input::File(dir.join("in/a.qoi")));
    b.inputs.push(Input::File(dir.join("in/b.qoi")));
    let r = b.run(&Default::default());
    let t = r.to_text(&dir);
    let doc = Document::read_json(t.as_bytes(), &ReadOptions::default()).unwrap();
    let root = doc.node(doc.root()).unwrap();
    assert_eq!(root.get("format").unwrap().as_str(), Some("brightkiln_report"));
    assert_eq!(root.get("version").unwrap().as_i64(), Some(1));
    let items = root.get("items").unwrap();
    let (a, bad) = (items.at(0).unwrap(), items.at(1).unwrap());
    assert_eq!(a.get("path").unwrap().as_str(), Some(Path::new("in").join("a.qoi").to_str().unwrap()));
    assert_eq!(a.get("error_kind").unwrap().kind(), crate::data::Kind::Null);
    let crate::imaging::batch::ItemStatus::Failed(e) = &r.items[1].status else { panic!("{:?}", r.items[1].status) };
    assert_eq!(e.kind, ErrorKind::Format);
    assert_eq!(bad.get("error_kind").unwrap().as_str(), Some("format"));
    assert_eq!(bad.get("error").unwrap().as_str(), Some(e.to_string().as_str()));
    assert_eq!(root.get("error_kind").unwrap().kind(), crate::data::Kind::Null);
    // the data tree is as before: no header, no kinds, paths as given
    let d = r.to_data();
    let dr = d.node(d.root()).unwrap();
    assert!(dr.get("format").is_none() && dr.get("error_kind").is_none());
    let di = dr.get("items").unwrap().at(1).unwrap();
    assert!(di.get("error_kind").is_none());
    assert_eq!(di.get("path").unwrap().as_str(), Some(dir.join("in/b.qoi").to_str().unwrap()));
    // saved: paths relative to the file's folder
    r.save(dir.join("report.json")).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("report.json")).unwrap(), t);
    assert!(Report::default().to_text("".as_ref()).contains("\"error_kind\": null"));
    std::fs::remove_dir_all(&dir).unwrap();
}
