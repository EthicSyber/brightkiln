//! Neighbourhood shapes for the median and morphology.

use crate::imaging::ImagingError;

/// The neighbourhood a [`median`](super::median) or [`morphology`](super::morphology) result looks at.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A square of side `2 * radius + 1` (the default).
    #[default]
    Square,
    /// A disk: the cells (dx, dy) with dx² + dy² <= radius × (radius + 1) (radius 1 is the full 3 x 3 square,
    /// radius 2 the 5 x 5 square without its corners).
    Disk,
    /// Any set of cells, given row by row (`true` = in the neighbourhood) with its centre at
    /// (`(width - 1) / 2`, `(height - 1) / 2`); the radius is then ignored.
    Custom {
        /// Width in cells.
        width: u32,
        /// Height in cells.
        height: u32,
        /// `width * height` flags, row by row.
        cells: Vec<bool>,
    },
}

/// Cell offsets (dx, dy).
pub(crate) type Cells = Vec<(i32, i32)>;

/// A neighbourhood as rows of cell offsets.
pub(crate) struct Window {
    /// For each row offset dy (from `-up` to `down`), the sorted dx offsets in the window.
    pub(crate) rows: Vec<Vec<i32>>,
    /// How far the window reaches left, right, up and down.
    pub(crate) left: usize,
    pub(crate) right: usize,
    pub(crate) up: usize,
    pub(crate) down: usize,
}

impl Window {
    pub(crate) fn new(shape: &Shape, radius: u32, max_radius: u32) -> Result<Window, ImagingError> {
        match shape {
            Shape::Square | Shape::Disk => {
                if radius > max_radius {
                    return Err(ImagingError::invalid(format!("this filter's radius is at most {max_radius}")));
                }
                let r = radius as i32;
                let lim = radius as i64 * (radius as i64 + 1);
                let rows = (-r..=r)
                    .map(|dy| {
                        (-r..=r).filter(|&dx| *shape == Shape::Square || (dx * dx + dy * dy) as i64 <= lim).collect()
                    })
                    .collect();
                let r = radius as usize;
                Ok(Window { rows, left: r, right: r, up: r, down: r })
            }
            Shape::Custom { width, height, cells } => {
                let (w, h) = (*width as usize, *height as usize);
                let side = 2 * max_radius as usize + 1;
                if w == 0 || h == 0 || w > side || h > side {
                    return Err(ImagingError::invalid(format!("a custom shape's side is 1 to {side} cells")));
                }
                if cells.len() != w * h {
                    return Err(ImagingError::invalid("a custom shape has width x height cells"));
                }
                if !cells.iter().any(|&c| c) {
                    return Err(ImagingError::invalid("a custom shape has at least one cell"));
                }
                let (ax, ay) = ((w - 1) / 2, (h - 1) / 2);
                let rows = (0..h)
                    .map(|j| (0..w).filter(|&i| cells[j * w + i]).map(|i| i as i32 - ax as i32).collect())
                    .collect();
                Ok(Window { rows, left: ax, right: w - 1 - ax, up: ay, down: h - 1 - ay })
            }
        }
    }

    /// The cells (dx, dy) that leave the window and that enter it when it moves one pixel right.
    pub(crate) fn steps(&self) -> (Cells, Cells) {
        let (mut out, mut inn) = (Vec::new(), Vec::new());
        for (j, row) in self.rows.iter().enumerate() {
            let dy = j as i32 - self.up as i32;
            for &dx in row {
                if !row.contains(&(dx - 1)) {
                    out.push((dx, dy));
                }
                if !row.contains(&(dx + 1)) {
                    inn.push((dx + 1, dy));
                }
            }
        }
        (out, inn)
    }
}
