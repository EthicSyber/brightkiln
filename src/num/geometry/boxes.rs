//! A tree of boxes, to find those that meet another one.

use super::super::array::room;
use super::super::NumError;
use super::triangulate::along;

/// The lowest x and y, and the highest.
type Box4 = [i64; 4];

/// Boxes of whole numbers, in a tree of which each node has four below it.
pub(super) struct Boxes {
    /// The boxes in the order of the tree, and above them those around each four, up to one.
    levels: Vec<Vec<Box4>>,
    order: Vec<u32>,
}

fn meets(a: &Box4, b: &Box4) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn around(all: &[Box4]) -> Box4 {
    all.iter().fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |m, b| {
        [m[0].min(b[0]), m[1].min(b[1]), m[2].max(b[2]), m[3].max(b[3])]
    })
}

impl Boxes {
    pub(super) fn new(all: Vec<Box4>) -> Result<Boxes, NumError> {
        // along a line that goes everywhere, so that neighbours in the list are near each other
        let whole = around(&all);
        let wide = if all.is_empty() { 1 } else { (whole[2] - whole[0]).max(whole[3] - whole[1]).max(1) };
        let shift = (64 - wide.leading_zeros()).saturating_sub(15);
        let mut keys: Vec<(u32, u32)> = room(all.len())?;
        keys.extend(all.iter().enumerate().map(|(i, b)| {
            let middle = |a: usize| (((b[a] - whole[a]) + (b[a + 2] - whole[a])) >> (shift + 1)) as u32;
            (along(middle(0), middle(1)), i as u32)
        }));
        keys.sort_unstable();
        let (mut order, mut first) = (room(all.len())?, room(all.len())?);
        order.extend(keys.iter().map(|k| k.1));
        first.extend(keys.iter().map(|k| all[k.1 as usize]));
        let mut levels = vec![first];
        while let Some(last) = levels.last().filter(|l| l.len() > 1) {
            levels.push(last.chunks(4).map(around).collect());
        }
        Ok(Boxes { levels, order })
    }

    /// Calls `f` with the place of each box that meets this one.
    pub(super) fn meet(&self, with: Box4, mut f: impl FnMut(usize) -> Result<(), NumError>) -> Result<(), NumError> {
        let top = self.levels.len() - 1;
        if self.order.is_empty() || !meets(&self.levels[top][0], &with) {
            return Ok(());
        }
        let mut open = vec![(top, 0usize)];
        while let Some((level, i)) = open.pop() {
            if level == 0 {
                f(self.order[i] as usize)?;
                continue;
            }
            let below = &self.levels[level - 1];
            open.extend(
                (4 * i..(4 * i + 4).min(below.len())).filter(|j| meets(&below[*j], &with)).map(|j| (level - 1, j)),
            );
        }
        Ok(())
    }
}
