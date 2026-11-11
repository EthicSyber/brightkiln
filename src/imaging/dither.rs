//! Dithering: spreading rounding error when a conversion loses precision.

/// How a conversion hides banding when it loses precision: floats or 16 bits to fewer bits, or any colour to a
/// palette. It does nothing when precision does not shrink. Alpha values of exactly 0 or 1 are never dithered,
/// so opaque pixels stay opaque and clear ones clear.
///
/// ```
/// use brightkiln::imaging::{ConvertOptions, Dither, PixelFormat, Raster};
/// // A flat 16-bit grey halfway between two 8-bit codes.
/// let mut img = Raster::new(8, 8, PixelFormat::GREY16).unwrap();
/// let v = 100.5 / 255.0;
/// img.fill([v, v, v, 1.0]);
/// let plain = img.convert(PixelFormat::GREY8, &ConvertOptions::default()).unwrap();
/// let o = ConvertOptions { dither: Dither::Ordered { size: 4, amount: None }, ..ConvertOptions::default() };
/// let dithered = img.convert(PixelFormat::GREY8, &o).unwrap().to_bytes();
/// assert!(plain.to_bytes().iter().all(|&v| v == plain.to_bytes()[0])); // rounding gives one flat code
/// let sum: u32 = dithered.iter().map(|&v| v as u32).sum();
/// assert_eq!(sum, 100 * 32 + 101 * 32); // dithering mixes the two neighbouring codes evenly
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Dither {
    /// Round every value to the nearest code (the default).
    #[default]
    None,
    /// Add a threshold pattern before rounding: a square Bayer matrix of side `size` (2, 4, 8 or 16) placed at the
    /// image's own pixel coordinates, so the result does not depend on tiles, threads or regions. `amount` is the
    /// spread of the pattern in normalized units; `None` means one code of the target depth, or, for a palette,
    /// the median distance from each palette entry to its nearest neighbour.
    Ordered {
        /// Side of the threshold matrix: 2, 4, 8 or 16.
        size: u32,
        /// Spread of the pattern (`None`: automatic).
        amount: Option<f32>,
    },
    /// Error diffusion: each pixel's rounding error is passed on to neighbours not yet visited. It runs in image
    /// order (rows top to bottom), one thread, over the whole raster (or over the rectangle given to a rectangle
    /// read or write, whose result therefore depends on the rectangle).
    Diffusion {
        /// Which neighbours receive the error, and how much.
        kernel: DiffusionKernel,
        /// Run odd rows right to left (mirroring the kernel), which avoids diagonal streaks.
        serpentine: bool,
    },
}

/// Error-diffusion kernels: which not-yet-visited neighbours receive a pixel's error, in what shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiffusionKernel {
    /// Floyd-Steinberg: four neighbours, two rows (7, 3, 5, 1 sixteenths).
    FloydSteinberg,
    /// Jarvis, Judice and Ninke: twelve neighbours over three rows (forty-eighths); smooth, slower.
    JarvisJudiceNinke,
    /// Stucki: twelve neighbours over three rows (forty-seconds); sharper than Jarvis, Judice and Ninke.
    Stucki,
    /// Burkes: seven neighbours over two rows (thirty-seconds).
    Burkes,
    /// Sierra: ten neighbours over three rows (thirty-seconds).
    Sierra,
    /// Sierra Lite: three neighbours (quarters); fast.
    SierraLite,
    /// Atkinson: six neighbours, passing on only three quarters of the error; high contrast.
    Atkinson,
}

impl DiffusionKernel {
    /// (dx, dy, numerator) taps and the divisor.
    fn taps(self) -> (&'static [(i8, u8, u8)], u8) {
        match self {
            DiffusionKernel::FloydSteinberg => (&[(1, 0, 7), (-1, 1, 3), (0, 1, 5), (1, 1, 1)], 16),
            DiffusionKernel::JarvisJudiceNinke => (
                &[
                    (1, 0, 7),
                    (2, 0, 5),
                    (-2, 1, 3),
                    (-1, 1, 5),
                    (0, 1, 7),
                    (1, 1, 5),
                    (2, 1, 3),
                    (-2, 2, 1),
                    (-1, 2, 3),
                    (0, 2, 5),
                    (1, 2, 3),
                    (2, 2, 1),
                ],
                48,
            ),
            DiffusionKernel::Stucki => (
                &[
                    (1, 0, 8),
                    (2, 0, 4),
                    (-2, 1, 2),
                    (-1, 1, 4),
                    (0, 1, 8),
                    (1, 1, 4),
                    (2, 1, 2),
                    (-2, 2, 1),
                    (-1, 2, 2),
                    (0, 2, 4),
                    (1, 2, 2),
                    (2, 2, 1),
                ],
                42,
            ),
            DiffusionKernel::Burkes => {
                (&[(1, 0, 8), (2, 0, 4), (-2, 1, 2), (-1, 1, 4), (0, 1, 8), (1, 1, 4), (2, 1, 2)], 32)
            }
            DiffusionKernel::Sierra => (
                &[
                    (1, 0, 5),
                    (2, 0, 3),
                    (-2, 1, 2),
                    (-1, 1, 4),
                    (0, 1, 5),
                    (1, 1, 4),
                    (2, 1, 2),
                    (-1, 2, 2),
                    (0, 2, 3),
                    (1, 2, 2),
                ],
                32,
            ),
            DiffusionKernel::SierraLite => (&[(1, 0, 2), (-1, 1, 1), (0, 1, 1)], 4),
            DiffusionKernel::Atkinson => (&[(1, 0, 1), (2, 0, 1), (-1, 1, 1), (0, 1, 1), (1, 1, 1), (0, 2, 1)], 8),
        }
    }
}

/// Threshold offsets (in -0.5..0.5) of a Bayer matrix of side `size`, row by row; `None` for an unsupported size.
pub(crate) fn bayer(size: u32) -> Option<Vec<f32>> {
    if !matches!(size, 2 | 4 | 8 | 16) {
        return None;
    }
    let mut m = vec![0u32];
    let mut n = 1usize;
    while n < size as usize {
        let n2 = n * 2;
        let mut next = vec![0u32; n2 * n2];
        for y in 0..n2 {
            for x in 0..n2 {
                let q = match (x >= n, y >= n) {
                    (false, false) => 0,
                    (true, false) => 2,
                    (false, true) => 3,
                    (true, true) => 1,
                };
                next[y * n2 + x] = 4 * m[(y % n) * n + x % n] + q;
            }
        }
        m = next;
        n = n2;
    }
    let cells = (n * n) as f32;
    Some(m.iter().map(|&v| (v as f32 + 0.5) / cells - 0.5).collect())
}

const PAD: usize = 2;

/// Error rows for one run of error diffusion (the current row and the two below it).
pub(crate) struct Diffusion {
    taps: Vec<(isize, usize, f32)>,
    serpentine: bool,
    rows: [Vec<[f32; 4]>; 3],
    row: usize,
}

impl Diffusion {
    pub(crate) fn new(kernel: DiffusionKernel, serpentine: bool, w: usize) -> Diffusion {
        let (taps, div) = kernel.taps();
        let taps = taps.iter().map(|&(dx, dy, n)| (dx as isize, dy as usize, n as f32 / div as f32)).collect();
        let row = vec![[0.0f32; 4]; w + 2 * PAD];
        Diffusion { taps, serpentine, rows: [row.clone(), row.clone(), row], row: 0 }
    }

    /// Whether the current row runs right to left.
    pub(crate) fn reversed(&self) -> bool {
        self.serpentine && self.row % 2 == 1
    }

    /// The error gathered so far for pixel `x` of the current row.
    pub(crate) fn take(&self, x: usize) -> [f32; 4] {
        self.rows[0][x + PAD]
    }

    /// Passes pixel `x`'s error on to its neighbours (mirrored when the row runs right to left).
    pub(crate) fn spread(&mut self, x: usize, err: [f32; 4]) {
        let rev = self.reversed();
        for &(dx, dy, w) in &self.taps {
            let dx = if rev { -dx } else { dx };
            let cell = &mut self.rows[dy][(x + PAD).wrapping_add_signed(dx)];
            for (c, e) in cell.iter_mut().zip(err) {
                *c += e * w;
            }
        }
    }

    /// Moves on to the next row.
    pub(crate) fn next_row(&mut self) {
        self.rows.rotate_left(1);
        self.rows[2].fill([0.0; 4]);
        self.row += 1;
    }
}
