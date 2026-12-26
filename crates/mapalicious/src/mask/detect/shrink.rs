//! Area averaging, in integers so that it is exact and the same everywhere.

use super::grid::Grid;
use crate::Image;

pub(super) struct Shrunk {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) rgb: Vec<[u8; 3]>,
}

impl Shrunk {
    pub(super) fn grid(&self) -> Grid {
        Grid::new(self.width, self.height)
    }
}

/// For each of `to` pixels, the source pixels it covers out of `from`, and how
/// much of each, in units of `1 / to` of a source pixel. The weights of one add
/// up to `from`.
fn overlaps(from: usize, to: usize) -> impl Iterator<Item = impl Iterator<Item = (usize, u64)>> {
    (0..to).map(move |i| {
        let (start, end) = (i * from, (i + 1) * from);
        (start / to..end.div_ceil(to)).map(move |j| {
            let length = end.min((j + 1) * to) - start.max(j * to);
            (j, length as u64)
        })
    })
}

/// The picture no more than `widest` pixels wide, keeping its shape.
pub(super) fn shrink(image: &Image, widest: usize) -> Shrunk {
    let (from_width, from_height) = image.size();
    let width = from_width.min(widest);
    // Rounded to the nearest row, and never none.
    let height = ((from_height * width + from_width / 2) / from_width).max(1);
    let whole = (from_width * from_height) as u64;
    let columns: Vec<Vec<(usize, u64)>> =
        overlaps(from_width, width).map(Iterator::collect).collect();
    let mut rgb = Vec::with_capacity(width * height);
    let mut sums = vec![[0_u64; 3]; width];
    for rows in overlaps(from_height, height) {
        sums.fill([0; 3]);
        for (row, tall) in rows {
            let pixels = image.row(row);
            for (sum, column) in sums.iter_mut().zip(&columns) {
                let mut across = [0_u64; 3];
                for &(col, wide) in column {
                    for (total, &value) in across.iter_mut().zip(&pixels[col]) {
                        *total += u64::from(value) * wide;
                    }
                }
                for (total, value) in sum.iter_mut().zip(across) {
                    *total += value * tall;
                }
            }
        }
        #[allow(clippy::cast_possible_truncation, reason = "a mean of bytes")]
        rgb.extend(
            sums.iter()
                .map(|sum| sum.map(|total| ((total + whole / 2) / whole) as u8)),
        );
    }
    Shrunk { width, height, rgb }
}

#[cfg(test)]
mod tests;
