//! What is done to the first labelling, one region at a time.

use super::colour::{Colours, Lab};
use super::grid::{Grid, Regions};

pub(super) const SEA: u8 = 0;
pub(super) const LAND: u8 = 1;
pub(super) const UNSURE: u8 = 2;

/// Lines and lettering up to twice this wide go, in pixels of a picture 2048
/// wide: more for what is neither sea nor land by its colour, as ink is, than
/// for what may be a small island or a strait.
const LINE_REACH: usize = 2;
const SHORE_REACH: usize = 1;
/// A coast's colours are compared this far to each side of it and again this
/// far, likewise. A hard edge shows its whole step at once; the edge of sea ice
/// or cloud only a part of it.
const EDGE_REACH: usize = 6;
const FAR_REACH: usize = 24;
/// The most of the far step that the near one is across a soft edge.
const SOFT: f64 = 0.65;
/// A step too small to be a drawn edge, whatever lies further off.
const FAINT: f64 = 0.03;
/// The least of an unsure region's border that must be on sea for it to be sea
/// ice: polar ice runs far along the land too.
const SEA_BORDER: f64 = 0.25;

/// The largest unsure thing alone in the sea that is taken for lettering, and
/// the most land it may touch.
const LABEL: f64 = 5e-3;
const AFLOAT: f64 = 0.02;
/// How near the two tests for sea ice a region may come before its verdict is a
/// close thing.
const CLOSE_SHARE: f64 = 0.1;
const CLOSE_STEP: f64 = 0.15;
/// The smallest island or water kept, as a share of the globe.
const SPECK: f64 = 2e-5;
/// Water cut off from the sea and smaller than this is a lake: between the
/// Great Lakes, which are land, and the Caspian, which is sea.
const LAKE: f64 = 6e-4;
/// How much of its bounding box a region must fill to be a drawn box, its least
/// side as a share of the width, and the most of the globe it covers.
const FULL: f64 = 0.9;
const SIDE: f64 = 1.0 / 64.0;
const LARGEST: f64 = 0.1;

pub(super) fn scaled(reach: usize, width: usize) -> usize {
    ((reach * width + 1024) / 2048).max(1)
}

/// Where the sea is one flat colour the picture is a drawing, whose ink may be
/// of any colour.
pub(super) fn line_reach(width: usize, drawn: bool) -> impl Fn(u8) -> usize {
    move |class| {
        let reach = if drawn || class == UNSURE {
            LINE_REACH
        } else {
            SHORE_REACH
        };
        scaled(reach, width)
    }
}

/// What an unsure region borders, weighted by area: the sea and the land along
/// its edge, and the sums of the colour steps near and far across the former.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Border {
    sea: f64,
    land: f64,
    step: f64,
    far: f64,
}

/// Whether a region of this share of the globe is land or sea, and whether that
/// was a close thing. It is sea if a fair part of its border is on sea and the
/// colour changes gently there, as at the edge of sea ice or cloud; ice on land
/// ends sharply at the water.
fn verdict(border: Border, area: f64) -> (u8, bool) {
    let Border {
        sea,
        land,
        step,
        far,
    } = border;
    if sea <= 0.0 {
        return (LAND, false);
    }
    // Lettering and little clouds, out at sea and nowhere near land.
    if area < LABEL && land <= AFLOAT * sea {
        return (SEA, false);
    }
    let share = sea / (sea + land);
    let gentle = step < (SOFT * far).max(FAINT * sea);
    let close = (share - SEA_BORDER).abs() < CLOSE_SHARE || (step / far - SOFT).abs() < CLOSE_STEP;
    let is_sea = share > SEA_BORDER && gentle;
    (if is_sea { SEA } else { LAND }, close)
}

/// Makes each unsure region land or sea by what it borders. Gives the share of
/// the globe where that was a close thing.
pub(super) fn settle(grid: &Grid, labels: &mut [u8], colours: &Colours) -> f64 {
    let regions = grid.regions(labels);
    let mut borders = vec![Border::default(); regions.areas.len()];
    let lab = |i: usize| -> Lab { colours.cells[usize::from(colours.of[i])].lab };
    let reach = scaled(EDGE_REACH, grid.width);
    let deep = scaled(FAR_REACH, grid.width);
    for at in (0..grid.len()).filter(|&i| labels[i] == UNSURE) {
        let border = &mut borders[regions.of[at] as usize];
        #[allow(clippy::cast_precision_loss, reason = "a weight")]
        let weight = grid.weight(at) as f64;
        for (way, next) in ways(grid, at) {
            if labels[next] == LAND {
                border.land += weight;
            } else if labels[next] == SEA {
                border.sea += weight;
                // The step between places as far each side of the edge.
                let across = |reach: usize| {
                    let inside = walk(grid, at, way ^ 1, reach - 1);
                    lab(inside).distance(lab(walk(grid, next, way, reach - 1)))
                };
                border.step += weight * across(reach);
                border.far += weight * across(deep);
            }
        }
    }
    let verdicts: Vec<(u8, bool)> = borders
        .into_iter()
        .zip(&regions.areas)
        .map(|(border, &area)| verdict(border, grid.part(area)))
        .collect();
    let mut close = 0;
    for (at, label) in labels.iter_mut().enumerate() {
        if *label == UNSURE {
            let (to, was_close) = verdicts[regions.of[at] as usize];
            *label = to;
            close += if was_close { grid.weight(at) } else { 0 };
        }
    }
    grid.part(close)
}

/// The neighbours of a pixel with the way to each: 0 east, 1 west, 2 north and
/// 3 south, so that `way ^ 1` is the way back.
pub(super) fn ways(grid: &Grid, at: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..4).filter_map(move |way| {
        let next = walk(grid, at, way, 1);
        (next != at).then_some((way, next))
    })
}

/// The pixel `steps` away, stopping at the end rows.
pub(super) fn walk(grid: &Grid, from: usize, way: usize, steps: usize) -> usize {
    let (width, height) = (grid.width, grid.height);
    let (row, col) = (from / width, from % width);
    let (row, col) = match way {
        0 => (row, (col + steps) % width),
        1 => (row, (col + width - steps % width) % width),
        2 => (row.saturating_sub(steps), col),
        _ => ((row + steps).min(height - 1), col),
    };
    row * width + col
}

/// Turns every region of `from` for which `is` holds into the other.
fn turn(grid: &Grid, labels: &mut [u8], from: u8, is: impl Fn(&Regions, usize) -> bool) {
    let regions = grid.regions(labels);
    let chosen: Vec<bool> = (0..regions.areas.len()).map(|r| is(&regions, r)).collect();
    for (label, &region) in labels.iter_mut().zip(&regions.of) {
        if *label == from && chosen[region as usize] {
            *label = from ^ 1;
        }
    }
}

/// Removes title boxes and keys: land that fills an upright rectangle, which no
/// coast does.
pub(super) fn clear_boxes(grid: &Grid, labels: &mut [u8]) {
    let regions = grid.regions(labels);
    let count = regions.areas.len();
    let words = grid.width.div_ceil(64);
    let mut pixels = vec![0_usize; count];
    let mut rows = vec![(usize::MAX, 0); count];
    let mut columns = vec![0_u64; count * words];
    for (at, &region) in regions.of.iter().enumerate() {
        let region = region as usize;
        let (row, col) = (at / grid.width, at % grid.width);
        pixels[region] += 1;
        rows[region] = (rows[region].0.min(row), rows[region].1.max(row));
        columns[region * words + col / 64] |= 1 << (col % 64);
    }
    #[allow(clippy::cast_precision_loss, reason = "pixel counts")]
    let boxed: Vec<bool> = (0..count)
        .map(|r| {
            let wide: u32 = columns[r * words..][..words]
                .iter()
                .map(|w| w.count_ones())
                .sum();
            let (wide, tall) = (wide as usize, rows[r].1 - rows[r].0 + 1);
            let side = SIDE * grid.width as f64;
            // A polar cap goes all the way round, and is no box.
            wide < grid.width
                && grid.part(regions.areas[r]) < LARGEST
                && wide as f64 >= side
                && tall as f64 >= side
                && pixels[r] as f64 >= FULL * (wide * tall) as f64
        })
        .collect();
    for (label, &region) in labels.iter_mut().zip(&regions.of) {
        if *label == LAND && boxed[region as usize] {
            *label = SEA;
        }
    }
}

/// Drops islands, then water, too small to matter.
pub(super) fn clear_specks(grid: &Grid, labels: &mut [u8]) {
    for class in [LAND, SEA] {
        turn(grid, labels, class, |regions, r| {
            grid.part(regions.areas[r]) < SPECK
        });
    }
}

/// Gives small enclosed water to the land. The largest water is the sea, however
/// small.
pub(super) fn fill_lakes(grid: &Grid, labels: &mut [u8]) {
    let regions = grid.regions(labels);
    let largest = labels
        .iter()
        .zip(&regions.of)
        .filter(|&(&label, _)| label == SEA)
        .map(|(_, &r)| regions.areas[r as usize])
        .max()
        .unwrap_or(0);
    turn(grid, labels, SEA, |regions, r| {
        regions.areas[r] < largest && grid.part(regions.areas[r]) < LAKE
    });
}

#[cfg(test)]
mod tests;
