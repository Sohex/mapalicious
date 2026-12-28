//! The colours of a picture, gathered into cells of near-alike ones, and what
//! each says about land.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::ColourGroup;
use super::grid::Grid;
use super::steps::{LAND, SEA, UNSURE};

/// Cells to a side of the RGB cube, as a number of bits.
const BITS: u32 = 5;

/// The least chroma, in Oklab, at which a colour is more than a shade of grey.
pub(super) const CHROMA: f64 = 0.02;
/// Pale colours, such as ice and snow, say little even when a little blue.
const PALE_LIGHTNESS: f64 = 0.8;
const PALE_CHROMA: f64 = 0.045;
/// The hues taken for blue water, in degrees, and how far towards blue from
/// grey one must be.
const BLUE_HUES: std::ops::RangeInclusive<f64> = 190.0..=300.0;
const BLUE: f64 = 0.025;
/// Teal is greener than that. It is taken for water only where this much of
/// the globe or more is teal and not already blue: a few teal lakes are no sea.
const TEAL_HUE: f64 = 170.0;
const TEAL: f64 = 0.06;
const TEAL_SEA: f64 = 0.06;
/// Beside a teal sea, a muted colour from green to teal does not say: it is
/// what ice fading into such a sea passes through.
const MUTED_HUES: std::ops::RangeInclusive<f64> = 130.0..=215.0;
const MUTED_CHROMA: f64 = 0.06;

/// How near a colour must be to the commonest to be the same flat paint.
const SAME: f64 = 0.012;
/// The least of the globe a flat sea covers, the least of everything bluish
/// that it makes up, and the most yellow it may be.
const FLAT_LEAST: f64 = 0.25;
const FLAT_OF_BLUE: f64 = 0.5;
const FLAT_YELLOW: f64 = 0.01;

/// The most groups the pixels are sorted into for a user to flip, and how near
/// a colour must be to a group's first to join it.
const GROUPS: usize = 10;
const ALIKE: f64 = 0.08;

/// Lightness, green to red and blue to yellow.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Lab(pub(super) [f64; 3]);

impl Lab {
    /// Björn Ottosson's Oklab of an sRGB colour.
    pub(super) fn of(rgb: [u8; 3]) -> Self {
        let [red, green, blue] = rgb.map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        let l = (0.412_221_470_8 * red + 0.536_332_536_3 * green + 0.051_445_992_9 * blue).cbrt();
        let m = (0.211_903_498_2 * red + 0.680_699_545_1 * green + 0.107_396_956_6 * blue).cbrt();
        let s = (0.088_302_461_9 * red + 0.281_718_837_6 * green + 0.629_978_700_5 * blue).cbrt();
        Self([
            0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
            1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
            0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
        ])
    }

    pub(super) fn distance(self, other: Self) -> f64 {
        let [l, a, b] = [0, 1, 2].map(|k| self.0[k] - other.0[k]);
        (l * l + a * a + b * b).sqrt()
    }

    pub(super) fn chroma(self) -> f64 {
        self.0[1].hypot(self.0[2])
    }

    pub(super) fn yellow(self) -> f64 {
        self.0[2]
    }

    /// Light with hardly any colour, as ice and snow are.
    pub(super) fn is_pale(self) -> bool {
        self.0[0] > PALE_LIGHTNESS && self.chroma() < PALE_CHROMA
    }

    /// In degrees round from red.
    pub(super) fn hue(self) -> f64 {
        let [_, a, b] = self.0;
        b.atan2(a).to_degrees().rem_euclid(360.0)
    }

    fn is_blue(self) -> bool {
        self.yellow() < -BLUE && BLUE_HUES.contains(&self.hue())
    }

    /// Far towards green from grey, at a hue no greener than teal's. The
    /// bluest of these are blue too.
    fn is_teal(self) -> bool {
        self.0[1] < -TEAL && self.hue() >= TEAL_HUE
    }

    /// What this colour alone says, in a picture with a teal sea or without.
    pub(super) fn class(self, teal_sea: bool) -> u8 {
        if self.is_pale() || self.chroma() < CHROMA {
            UNSURE
        } else if self.is_blue() || teal_sea && self.is_teal() {
            SEA
        } else if teal_sea && self.chroma() < MUTED_CHROMA && MUTED_HUES.contains(&self.hue()) {
            UNSURE
        } else {
            LAND
        }
    }
}

/// One cell of the cube that has pixels.
pub(super) struct Cell {
    pub(super) area: u64,
    pub(super) rgb: [u8; 3],
    pub(super) lab: Lab,
}

pub(super) struct Colours {
    pub(super) cells: Vec<Cell>,
    /// The cell of each pixel.
    pub(super) of: Vec<u16>,
    /// Whether teal is water here.
    pub(super) teal_sea: bool,
}

impl Colours {
    pub(super) fn new(grid: &Grid, rgb: &[[u8; 3]]) -> Self {
        const NONE: u16 = u16::MAX;
        let key = |p: [u8; 3]| {
            p.iter().fold(0_usize, |key, &v| {
                key << BITS | usize::from(v >> (8 - BITS))
            })
        };
        let mut index = vec![NONE; 1 << (3 * BITS)];
        let mut sums: Vec<(u64, [u64; 3])> = Vec::new();
        let of = rgb
            .iter()
            .enumerate()
            .map(|(i, &pixel)| {
                let slot = &mut index[key(pixel)];
                if *slot == NONE {
                    #[allow(clippy::cast_possible_truncation, reason = "at most 2^15 cells")]
                    let new = sums.len() as u16;
                    *slot = new;
                    sums.push((0, [0; 3]));
                }
                let (area, sum) = &mut sums[usize::from(*slot)];
                let weight = grid.weight(i);
                *area += weight;
                for (total, &value) in sum.iter_mut().zip(&pixel) {
                    *total += weight * u64::from(value);
                }
                *slot
            })
            .collect();
        let cells: Vec<Cell> = sums
            .into_iter()
            .map(|(area, sum)| {
                // The rows at the poles may have no weight to speak of.
                let by = area.max(1);
                #[allow(clippy::cast_possible_truncation, reason = "a mean of bytes")]
                let rgb = sum.map(|total| ((total + by / 2) / by) as u8);
                Cell {
                    area,
                    rgb,
                    lab: Lab::of(rgb),
                }
            })
            .collect();
        let share = |is: fn(Lab) -> bool| -> u64 {
            cells.iter().filter(|c| is(c.lab)).map(|c| c.area).sum()
        };
        #[allow(clippy::cast_precision_loss, reason = "shares")]
        let teal_sea = share(|lab| lab.is_teal() && !lab.is_blue()) as f64
            >= TEAL_SEA * share(|_| true) as f64;
        Self {
            cells,
            of,
            teal_sea,
        }
    }

    /// The one colour the sea is painted, if it is painted so.
    pub(super) fn flat_sea(&self) -> Option<Lab> {
        let flat = self.cells.iter().max_by_key(|c| c.area)?.lab;
        let (mut same, mut bluish, mut all) = (0, 0, 0);
        for cell in &self.cells {
            let alike = cell.lab.distance(flat) <= SAME;
            all += cell.area;
            same += if alike { cell.area } else { 0 };
            bluish += if alike || cell.lab.class(self.teal_sea) == SEA {
                cell.area
            } else {
                0
            };
        }
        #[allow(clippy::cast_precision_loss, reason = "shares")]
        let is_flat = same as f64 >= FLAT_LEAST * all as f64
            && same as f64 >= FLAT_OF_BLUE * bluish as f64
            && flat.yellow() <= FLAT_YELLOW;
        is_flat.then_some(flat)
    }

    /// Sea, land or unsure for each pixel, by its colour. Where the sea is one
    /// flat colour, nothing else is sea.
    pub(super) fn classes(&self, flat: Option<&Lab>) -> Vec<u8> {
        let by_cell: Vec<u8> = self
            .cells
            .iter()
            .map(|cell| match flat {
                Some(&flat) if cell.lab.distance(flat) <= SAME => SEA,
                Some(_) if cell.lab.class(self.teal_sea) == SEA => UNSURE,
                _ => cell.lab.class(self.teal_sea),
            })
            .collect();
        self.of.iter().map(|&c| by_cell[usize::from(c)]).collect()
    }

    /// The cells, to be taken the largest area first, then by colour, then in
    /// order. A heap, which adds far less to the browser's download than a
    /// sort.
    pub(super) fn commonest(&self) -> BinaryHeap<(u64, Reverse<[u8; 3]>, Reverse<usize>)> {
        (self.cells.iter().enumerate())
            .map(|(i, c)| (c.area, Reverse(c.rgb), Reverse(i)))
            .collect()
    }

    /// The cells sorted into a few groups of like colour: the commonest first,
    /// each joining the group it is near or else starting one, while there is
    /// room, and otherwise the nearest.
    fn cluster(&self) -> Vec<usize> {
        let mut order = self.commonest();
        let mut firsts: Vec<Lab> = Vec::new();
        let mut group = vec![0; self.cells.len()];
        while let Some((_, _, Reverse(i))) = order.pop() {
            let lab = self.cells[i].lab;
            let away = |g: usize| lab.distance(firsts[g]);
            let nearest = (0..firsts.len()).min_by(|&g, &h| away(g).total_cmp(&away(h)));
            group[i] = match nearest {
                Some(g) if away(g) <= ALIKE || firsts.len() == GROUPS => g,
                _ => {
                    firsts.push(lab);
                    firsts.len() - 1
                }
            };
        }
        group
    }

    /// The groups a user may flip, and the group of each pixel.
    pub(super) fn groups(&self, grid: &Grid, labels: &[u8]) -> (Vec<ColourGroup>, Vec<u8>) {
        let cluster = self.cluster();
        let mut sums = [(0_u64, 0_u64, [0_u64; 3]); GROUPS];
        for (cell, &group) in self.cells.iter().zip(&cluster) {
            let (area, _, colour) = &mut sums[group];
            *area += cell.area;
            for (total, &value) in colour.iter_mut().zip(&cell.rgb) {
                *total += cell.area * u64::from(value);
            }
        }
        for (i, &cell) in self.of.iter().enumerate() {
            if labels[i] == LAND {
                sums[cluster[usize::from(cell)]].1 += grid.weight(i);
            }
        }
        // Groups are numbered as they are started, so those in use come first.
        let used = cluster.iter().max().map_or(0, |&last| last + 1);
        #[allow(clippy::cast_possible_truncation, reason = "a mean of bytes")]
        let groups = sums[..used]
            .iter()
            .map(|&(area, land, colour)| ColourGroup {
                colour: colour.map(|total| (total / area.max(1)) as u8),
                area: grid.part(area),
                land: land * 2 > area,
            })
            .collect();
        #[allow(clippy::cast_possible_truncation, reason = "a handful of groups")]
        let group_of = self
            .of
            .iter()
            .map(|&c| cluster[usize::from(c)] as u8)
            .collect();
        (groups, group_of)
    }
}

#[cfg(test)]
mod tests;
