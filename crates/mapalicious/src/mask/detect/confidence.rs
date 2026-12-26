//! How far to trust a mask.
//!
//! Each thing that has been seen to go with a wrong mask is measured and marked
//! from 0 to 1, and the confidence is the worst of the marks. Each mark's ends
//! were set on made-up worlds, so that the measure falls under
//! [`CONFIDENT`](super::CONFIDENT) about where it starts to go with wrong masks.

use std::fmt;

use super::colour::{CHROMA, Colours};
use super::grid::Grid;
use super::steps::{LAND, SEA, UNSURE, scaled, walk, ways};

/// What weighs against a mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// The picture is nearly all shades of grey.
    Grey,
    /// It is not twice as wide as tall.
    Shape,
    /// Its left and right edges do not meet, as a globe's must.
    Seam,
    /// Hardly any of it looks like sea.
    NoSea,
    /// Hardly any of it looks like land.
    NoLand,
    /// The sea is in pieces, with no ocean among them.
    ScatteredSea,
    /// Much of it has colours that could be land or sea.
    Colours,
    /// Pale areas may be ice on the sea or on land.
    Ice,
    /// What was taken for sea and for land are nearly the same colour.
    Alike,
    /// Much of the coast is no more than a gentle change of colour.
    FaintCoast,
    /// Painted in flat colours, more than one of which was taken for sea.
    Paints,
}

impl fmt::Display for Doubt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Grey => "it is nearly all shades of grey",
            Self::Shape => "it is not twice as wide as tall",
            Self::Seam => "its left and right edges do not meet, as those of a globe would",
            Self::NoSea => "hardly any of it looks like sea",
            Self::NoLand => "hardly any of it looks like land",
            Self::ScatteredSea => "what looks like sea is in pieces, with no ocean among them",
            Self::Colours => "much of it has colours that could be land or sea",
            Self::Ice => "pale areas may be ice on the sea or on land",
            Self::Alike => "what looks like sea and what looks like land are nearly one colour",
            Self::FaintCoast => "much of the coast is only a gentle change of colour",
            Self::Paints => "more than one of its flat colours was taken for sea",
        })
    }
}

/// What settling the unsure areas found, as shares of the globe.
#[derive(Clone, Copy, Debug)]
pub(super) struct Settled {
    pub(super) unsure: f64,
    pub(super) close: f64,
}

/// What the confidence is weighed from. Shares are of the globe's area.
#[derive(Clone, Copy, Debug)]
pub(super) struct Evidence {
    /// Width over height of the source.
    shape: f64,
    /// The share with a colour that is not a grey.
    coloured: f64,
    sea: f64,
    /// The largest water's share of all the sea.
    ocean: f64,
    /// The colour step across the antimeridian over that between other columns
    /// as far apart.
    seam: f64,
    settled: Settled,
    /// How much yellower the land is than the sea, on average.
    apart: f64,
    /// The share of the coast, between pixels sure of their colour, where the
    /// colour hardly changes.
    faint: f64,
    /// In a painted picture, the share of the sea in paints unlike its main one.
    paints: f64,
}

/// The reach to each side of a coast, and the least change of colour across it
/// that is not faint.
const COAST_REACH: usize = 6;
const COAST_STEP: f64 = 0.04;
/// How far in from the edges the seam is compared, so that a frame or a grid
/// line down one side only is passed over.
const SEAM_SKIP: usize = 4;
/// A picture is painted if this much of it is in this many colour cells.
const PAINTS: usize = 12;
const PAINTED: f64 = 0.85;
/// The least area of a paint that counts, and the least difference from the
/// main one.
const PAINT_AREA: f64 = 0.01;
const PAINT_APART: f64 = 0.06;

/// 0 at `none` and 1 at `full`, linear between, whichever way round they are.
fn ramp(value: f64, none: f64, full: f64) -> f64 {
    ((value - none) / (full - none)).clamp(0.0, 1.0)
}

impl Evidence {
    pub(super) fn gather(
        source: (usize, usize),
        grid: &Grid,
        colours: &Colours,
        classes: &[u8],
        labels: &[u8],
        settled: Settled,
    ) -> Self {
        let cell = |i: usize| &colours.cells[usize::from(colours.of[i])];
        let sea = grid.share(|i| labels[i] == SEA);
        let regions = grid.regions(labels);
        let ocean = (0..grid.len())
            .filter(|&i| labels[i] == SEA)
            .map(|i| regions.areas[regions.of[i] as usize])
            .max()
            .map_or(0.0, |area| grid.part(area));
        let yellow = |class: u8| {
            let (mut sum, mut area) = (0.0, 0.0);
            for (i, &label) in labels.iter().enumerate() {
                if label == class {
                    #[allow(clippy::cast_precision_loss, reason = "a weight")]
                    let weight = grid.weight(i) as f64;
                    sum += weight * cell(i).lab.yellow();
                    area += weight;
                }
            }
            sum / area
        };
        Self {
            #[allow(clippy::cast_precision_loss, reason = "a picture's sides")]
            shape: source.0 as f64 / source.1 as f64,
            coloured: grid.share(|i| cell(i).lab.chroma() >= CHROMA),
            sea,
            ocean: ocean / sea,
            seam: seam(grid, colours),
            settled,
            // Nothing to compare where there is only one of the two.
            apart: yellow(LAND) - yellow(SEA),
            faint: faint_coast(grid, colours, classes, labels),
            paints: paints(grid, colours, classes, labels),
        }
    }

    /// The confidence, which is the worst of the marks, and whose it is.
    pub(super) fn weigh(&self) -> (f64, Option<Doubt>) {
        let marks = [
            (Doubt::Grey, ramp(self.coloured, 0.05, 0.15)),
            (Doubt::Shape, ramp((self.shape - 2.0).abs(), 0.2, 0.0)),
            (Doubt::NoSea, ramp(self.sea, 0.0, 0.06)),
            (Doubt::NoLand, ramp(1.0 - self.sea, 0.0, 0.04)),
            (Doubt::Seam, ramp(self.seam, 3.2, 1.2)),
            (Doubt::ScatteredSea, ramp(self.ocean, 0.66, 0.9)),
            (Doubt::Colours, ramp(self.settled.unsure, 0.21, 0.05)),
            (Doubt::Ice, ramp(self.settled.close, 0.07, 0.01)),
            (Doubt::Alike, ramp(self.apart, 0.035, 0.065)),
            (Doubt::FaintCoast, ramp(self.faint, 0.25, 0.03)),
            (Doubt::Paints, ramp(self.paints, 0.25, 0.05)),
        ];
        let mut worst = (1.0, None);
        for (doubt, mark) in marks {
            // A mark that cannot be taken, such as with no sea, is no number,
            // and is passed over.
            if mark < worst.0 {
                worst = (mark, Some(doubt));
            }
        }
        worst
    }
}

/// How much more the colour changes across the antimeridian than between other
/// columns as far apart.
fn seam(grid: &Grid, colours: &Colours) -> f64 {
    let lab = |i: usize| colours.cells[usize::from(colours.of[i])].lab;
    let skip = scaled(SEAM_SKIP, grid.width);
    let apart = 2 * skip + 1;
    // The column whose partner lies as far past the edge as it is short of it.
    let straddling = (grid.width - 1).saturating_sub(skip);
    let (mut across, mut elsewhere) = (0.0, 0.0);
    for i in 0..grid.len() {
        let col = i % grid.width;
        let step = lab(i).distance(lab(i - col + (col + apart) % grid.width));
        if col == straddling {
            across += step;
        }
        elsewhere += step;
    }
    // Flat pictures have hardly any steps: a floor keeps one coast at the seam
    // from counting for much.
    #[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
    let typical = (elsewhere / grid.len() as f64).max(0.02);
    #[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
    let rows = grid.height as f64;
    across / rows / typical
}

fn faint_coast(grid: &Grid, colours: &Colours, classes: &[u8], labels: &[u8]) -> f64 {
    let lab = |i: usize| colours.cells[usize::from(colours.of[i])].lab;
    let reach = scaled(COAST_REACH, grid.width);
    let (mut all, mut faint) = (0_u32, 0_u32);
    for at in (0..grid.len()).filter(|&i| labels[i] == LAND) {
        for (way, next) in ways(grid, at).filter(|&(_, n)| labels[n] == SEA) {
            let inside = walk(grid, at, way ^ 1, reach - 1);
            let outside = walk(grid, next, way, reach - 1);
            // Ice and cloud have soft edges of their own.
            if classes[inside] != UNSURE && classes[outside] != UNSURE {
                all += 1;
                faint += u32::from(lab(inside).distance(lab(outside)) < COAST_STEP);
            }
        }
    }
    f64::from(faint) / f64::from(all.max(1))
}

fn paints(grid: &Grid, colours: &Colours, classes: &[u8], labels: &[u8]) -> f64 {
    let mut areas: Vec<u64> = colours.cells.iter().map(|c| c.area).collect();
    areas.sort_unstable_by(|a, b| b.cmp(a));
    if grid.part(areas.iter().take(PAINTS).sum()) < PAINTED {
        return 0.0;
    }
    // The sea by its own colour, cell by cell.
    let mut sea = vec![0; colours.cells.len()];
    for i in 0..grid.len() {
        if labels[i] == SEA && classes[i] == SEA {
            sea[usize::from(colours.of[i])] += grid.weight(i);
        }
    }
    let Some(main) = (0..sea.len()).max_by_key(|&c| sea[c]) else {
        return 0.0;
    };
    let unlike: u64 = (0..sea.len())
        .filter(|&c| {
            grid.part(sea[c]) > PAINT_AREA
                && colours.cells[c].lab.distance(colours.cells[main].lab) > PAINT_APART
        })
        .map(|c| sea[c])
        .sum();
    let all: u64 = sea.iter().sum();
    #[allow(clippy::cast_precision_loss, reason = "a share")]
    let share = unlike as f64 / all.max(1) as f64;
    share
}

#[cfg(test)]
mod tests;
