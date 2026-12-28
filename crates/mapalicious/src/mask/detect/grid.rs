//! A picture's pixels as places on the globe: columns join round the back, and
//! all of an end row meets at its pole.

use std::f64::consts::PI;

pub(in crate::mask) struct Grid {
    pub(super) width: usize,
    pub(super) height: usize,
    /// The area of a pixel in each row, in whole numbers so that sums do not
    /// depend on their order.
    weights: Vec<u64>,
    whole: u64,
}

/// The connected areas of equal value.
pub(in crate::mask) struct Regions {
    /// The region of each pixel, numbered from 0.
    pub(in crate::mask) of: Vec<u32>,
    /// The area of each region, in the grid's units.
    pub(super) areas: Vec<u64>,
}

impl Grid {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a weight of no more than 2^20"
    )]
    pub(in crate::mask) fn new(width: usize, height: usize) -> Self {
        let weights: Vec<u64> = (0..height)
            .map(|row| {
                let from_pole = (row as f64 + 0.5) / height as f64 * PI;
                (from_pole.sin() * f64::from(1 << 20)).round() as u64
            })
            .collect();
        let whole = weights.iter().sum::<u64>() * width as u64;
        Self {
            width,
            height,
            weights,
            whole,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.width * self.height
    }

    pub(in crate::mask) fn weight(&self, index: usize) -> u64 {
        self.weights[index / self.width]
    }

    /// An area in the grid's units as a share of the globe.
    #[allow(clippy::cast_precision_loss, reason = "a share")]
    pub(super) fn part(&self, area: u64) -> f64 {
        area as f64 / self.whole as f64
    }

    /// The share of the globe's area where `is` holds.
    pub(super) fn share(&self, mut is: impl FnMut(usize) -> bool) -> f64 {
        let area = (0..self.len())
            .filter(|&i| is(i))
            .map(|i| self.weight(i))
            .sum();
        self.part(area)
    }

    /// The pixels beside one: east and west round the globe, north and south
    /// where there are any.
    pub(super) fn beside(&self, index: usize) -> impl Iterator<Item = usize> {
        let (width, col) = (self.width, index % self.width);
        let start = index - col;
        [
            Some(start + (col + 1) % width),
            Some(start + (col + width - 1) % width),
            index.checked_sub(width),
            Some(index + width).filter(|&i| i < self.len()),
        ]
        .into_iter()
        .flatten()
    }

    /// The connected areas over which `of` is the same.
    pub(in crate::mask) fn regions<T: PartialEq + Copy>(&self, of: &[T]) -> Regions {
        const NONE: u32 = u32::MAX;
        let mut region = vec![NONE; self.len()];
        let mut areas = Vec::new();
        let mut stack = Vec::new();
        // The values already met at each pole, whose pixels there are all joined.
        let mut polar: [Vec<T>; 2] = [Vec::new(), Vec::new()];
        for first in 0..self.len() {
            if region[first] != NONE {
                continue;
            }
            #[allow(clippy::cast_possible_truncation, reason = "fewer than the pixels")]
            let number = areas.len() as u32;
            let mut area = 0;
            region[first] = number;
            stack.push(first);
            while let Some(at) = stack.pop() {
                area += self.weight(at);
                let mut join = |next: usize| {
                    if region[next] == NONE && of[next] == of[first] {
                        // A pixel met twice would go round for ever.
                        debug_assert_eq!(region[next], NONE, "a pixel met twice");
                        region[next] = number;
                        stack.push(next);
                    }
                };
                self.beside(at).for_each(&mut join);
                let row = at / self.width;
                for (pole, end) in [0, self.height - 1].into_iter().enumerate() {
                    if row == end && !polar[pole].contains(&of[first]) {
                        polar[pole].push(of[first]);
                        let start = end * self.width;
                        (start..start + self.width).for_each(&mut join);
                    }
                }
            }
            areas.push(area);
        }
        Regions { of: region, areas }
    }

    /// Takes out whatever is too thin to hold a square `2 * reach + 1` pixels
    /// across, such as drawn lines and lettering: what is left grows back over
    /// it, evenly from all sides. `reach` is asked of each value.
    pub(super) fn without_lines(&self, classes: &[u8], reach: impl Fn(u8) -> usize) -> Vec<u8> {
        const OPEN: u8 = u8::MAX;
        let mut out: Vec<u8> = (0..self.len())
            .map(|i| {
                if self.uniform_round(classes, i, reach(classes[i])) {
                    classes[i]
                } else {
                    OPEN
                }
            })
            .collect();
        let mut edge: Vec<usize> = (0..self.len()).collect();
        // Met once: a pixel in the next ring has a filled neighbour, so it is
        // filled there.
        let mut queued = vec![false; self.len()];
        loop {
            // All of a ring at once, so that the order of the pixels does not
            // matter.
            let grown: Vec<(usize, u8)> = edge
                .iter()
                .filter(|&&i| out[i] == OPEN)
                .filter_map(|&i| {
                    let mut votes = [0_u8; 3];
                    for next in self.beside(i).filter(|&n| out[n] != OPEN) {
                        votes[usize::from(out[next])] += 1;
                    }
                    let most = (0..3_u8).rev().max_by_key(|&v| votes[usize::from(v)])?;
                    (votes[usize::from(most)] > 0).then_some((i, most))
                })
                .collect();
            if grown.is_empty() {
                break;
            }
            for &(i, value) in &grown {
                debug_assert_eq!(out[i], OPEN, "a pixel grown over twice");
                out[i] = value;
            }
            edge = grown
                .iter()
                .flat_map(|&(i, _)| self.beside(i))
                .filter(|&n| out[n] == OPEN && !std::mem::replace(&mut queued[n], true))
                .collect();
        }
        // Nothing was wide enough to keep.
        for (kept, &class) in out.iter_mut().zip(classes) {
            if *kept == OPEN {
                *kept = class;
            }
        }
        out
    }

    /// The pixels with one of `of` in the square round them, `reach` to each
    /// side.
    pub(super) fn near(&self, of: &[bool], reach: usize) -> Vec<bool> {
        let (width, height) = (self.width, self.height);
        let mut along = vec![false; of.len()];
        for (row, out) in of.chunks(width).zip(along.chunks_mut(width)) {
            // How many are within reach, counted as the window moves round.
            let at = |col: usize| usize::from(row[col % width]);
            let mut count: usize = (0..=2 * reach)
                .map(|step| at(step + width * reach - reach))
                .sum();
            for (col, out) in out.iter_mut().enumerate() {
                *out = count > 0;
                let col = col + width * reach;
                count = count + at(col + reach + 1) - at(col - reach);
            }
        }
        let mut near = vec![false; of.len()];
        for col in 0..width {
            let at = |row: usize| usize::from(along[row * width + col]);
            let mut count: usize = (0..=reach.min(height - 1)).map(at).sum();
            for row in 0..height {
                near[row * width + col] = count > 0;
                if row + reach + 1 < height {
                    count += at(row + reach + 1);
                }
                if row >= reach {
                    count -= at(row - reach);
                }
            }
        }
        near
    }

    /// Whether the square round a pixel, `reach` to each side, is all one.
    pub(super) fn uniform_round<T: PartialEq>(&self, of: &[T], index: usize, reach: usize) -> bool {
        let row = index / self.width;
        let rows = row.saturating_sub(reach)..=(row + reach).min(self.height - 1);
        rows.into_iter().all(|r| {
            (0..=2 * reach).all(|step| {
                // The column, counted on past the edge so as not to go below zero.
                let c = (index + self.width * reach + step - reach) % self.width;
                of[r * self.width + c] == of[index]
            })
        })
    }
}

#[cfg(test)]
mod tests;
