//! A grid as an equirectangular picture, which is what the library draws.
//!
//! A cell reaches half way to its neighbours. Between the centres of cells a
//! quantity is interpolated, and then coloured; a category is that of the cell a
//! point is in. A cell with no data, and what no cell reaches, shows the
//! background.

use rayon::prelude::*;

use super::axes::{SLACK, goes_round, turn};
use super::choose::Grid;
use super::paint::Paint;
use crate::picture::Picture;

/// Columns of the picture to each column of the map. Then a picture pixel is
/// under a map pixel, and the renderer still reads it as it is.
const FINENESS: usize = 2;
/// The widest picture made, which is 384 MiB. A grid finer than this is sampled.
pub(super) const MAX_COLUMNS: usize = 1 << 14;

/// Where a row or column of the picture takes its value from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Take {
    first: usize,
    second: usize,
    /// How far from the first to the second.
    t: f64,
}

impl Take {
    fn only(cell: usize) -> Self {
        Self {
            first: cell,
            second: cell,
            t: 0.0,
        }
    }

    /// The cell the place is in.
    pub(super) fn nearest(self) -> usize {
        if self.t <= 0.5 {
            self.first
        } else {
            self.second
        }
    }
}

/// Where `at` falls among `places`, which are in ascending order with the cell
/// each belongs to. It may lie `before` the first or `after` the last by no more
/// than that.
fn bracket(places: &[(f64, usize)], at: f64, before: f64, after: f64) -> Option<Take> {
    let (first, last) = (places[0], places[places.len() - 1]);
    if at <= first.0 {
        return (first.0 - at <= before).then(|| Take::only(first.1));
    }
    if at >= last.0 {
        return (at - last.0 <= after).then(|| Take::only(last.1));
    }
    let over = places.partition_point(|&(place, _)| place <= at);
    let ((low, first), (high, second)) = (places[over - 1], places[over]);
    Some(Take {
        first,
        second,
        t: (at - low) / (high - low),
    })
}

fn ascending(places: impl Iterator<Item = f64>) -> Vec<(f64, usize)> {
    let mut places: Vec<(f64, usize)> = places.zip(0..).collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    places
}

/// The rows of a grid with these latitudes that the latitudes `wanted` take.
fn rows(lat: &[f64], wanted: impl Iterator<Item = f64>) -> Vec<Option<Take>> {
    // Southwards, so that they ascend from the north.
    let places = ascending(lat.iter().map(|v| -v));
    let end = places.len() - 1;
    let (north, south) = (-places[0].0, -places[end].0);
    let north_step = places[1].0 - places[0].0;
    let south_step = places[end].0 - places[end - 1].0;
    // A last row within a row of its pole stands for all the way to it.
    let reach = |gap: f64, step: f64| {
        if gap <= step + SLACK {
            f64::INFINITY
        } else {
            step / 2.0
        }
    };
    let before = reach(90.0 - north, north_step);
    let after = reach(south + 90.0, south_step);
    wanted
        .map(|at| bracket(&places, -at, before, after))
        .collect()
}

/// The columns of a grid with these longitudes that the longitudes `wanted`, in
/// -180..180, take.
fn columns(lon: &[f64], wanted: impl Iterator<Item = f64>) -> Vec<Option<Take>> {
    let steps: Vec<f64> = lon.windows(2).map(|w| turn(w[0], w[1])).collect();
    // In -180..=180.
    let wrapped = |v: f64| turn(0.0, v);
    if goes_round(lon) {
        // A last column that is the first again says nothing more.
        let again = steps.iter().sum::<f64>().abs() >= 360.0 - SLACK;
        let mut places = ascending(
            lon[..lon.len() - usize::from(again)]
                .iter()
                .map(|&v| wrapped(v)),
        );
        let (west, cell) = places[0];
        places.push((west + 360.0, cell));
        return wanted
            .map(|at| bracket(&places, west + (at - west).rem_euclid(360.0), 0.0, 0.0))
            .collect();
    }
    // Counted on from the first, so that crossing the antimeridian is no jump.
    let unwrapped = std::iter::once(0.0)
        .chain(steps)
        .scan(wrapped(lon[0]), |at, step| {
            *at += step;
            Some(*at)
        });
    let places = ascending(unwrapped);
    let last = places.len() - 1;
    let (west, first) = places[0];
    let before = (places[1].0 - west) / 2.0;
    let after = (places[last].0 - places[last - 1].0) / 2.0;
    wanted
        .map(|at| {
            let at = west + (at - west).rem_euclid(360.0);
            bracket(&places, at, 0.0, after)
                .or_else(|| (west + 360.0 - at <= before).then(|| Take::only(first)))
        })
        .collect()
}

/// The grid's value at a place, NaN if the cell there has none.
fn value(grid: &Grid, row: Take, column: Take, categories: bool) -> f64 {
    let width = grid.lon.values.len();
    let at = |row: usize, column: usize| grid.values[row * width + column];
    let here = at(row.nearest(), column.nearest());
    if categories || here.is_nan() {
        return here;
    }
    // Over those of the four that have data, so that a hole takes nothing from
    // the cells beside it.
    let (mut sum, mut weights) = (0.0, 0.0);
    for (row, down) in [(row.first, 1.0 - row.t), (row.second, row.t)] {
        for (column, across) in [(column.first, 1.0 - column.t), (column.second, column.t)] {
            let value = at(row, column);
            if !value.is_nan() {
                sum += value * down * across;
                weights += down * across;
            }
        }
    }
    sum / weights
}

/// The columns of the picture for a map `width` pixels wide: fine enough for the
/// map, and fine enough to hold every cell of the grid, within a limit.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "`as` saturates, and the result is limited"
)]
pub(super) fn picture_columns(width: usize, lat: &[f64], lon: &[f64]) -> usize {
    let across = lon.windows(2).map(|w| turn(w[0], w[1]).abs());
    let down = lat.windows(2).map(|w| (w[1] - w[0]).abs());
    let finest = across.chain(down).fold(360.0, f64::min);
    let cells = (360.0 / finest).ceil() as usize;
    let wanted = width.saturating_mul(FINENESS).max(cells);
    // Even, so that it is twice as wide as tall.
    wanted.min(MAX_COLUMNS).next_multiple_of(2)
}

/// The cells that the rows and the columns of an equirectangular picture
/// `across` wide take, `None` where the grid does not reach.
pub(super) fn places(
    lat: &[f64],
    lon: &[f64],
    across: usize,
) -> (Vec<Option<Take>>, Vec<Option<Take>>) {
    let down = across / 2;
    #[allow(clippy::cast_precision_loss, reason = "a picture's pixel")]
    let longitudes = (0..across).map(|c| (c as f64 + 0.5) / across as f64 * 360.0 - 180.0);
    #[allow(clippy::cast_precision_loss, reason = "a picture's pixel")]
    let latitudes = (0..down).map(|r| 90.0 - (r as f64 + 0.5) / down as f64 * 180.0);
    (rows(lat, latitudes), columns(lon, longitudes))
}

/// The picture of a grid, to be drawn into a map `width` pixels wide.
pub(super) fn picture(grid: &Grid, paint: &Paint, width: usize) -> Picture {
    let across = picture_columns(width, &grid.lat.values, &grid.lon.values);
    let down = across / 2;
    let (rows, columns) = places(&grid.lat.values, &grid.lon.values, across);
    let categories = paint.is_categories();
    let mut rgb = vec![0; across * down * 3];
    rgb.par_chunks_mut(across * 3)
        .zip(rows.par_iter())
        .for_each(|(out, &row)| {
            for (pixel, &column) in out.as_chunks_mut::<3>().0.iter_mut().zip(&columns) {
                let here = match (row, column) {
                    (Some(row), Some(column)) => value(grid, row, column, categories),
                    _ => f64::NAN,
                };
                *pixel = paint.colour(here);
            }
        });
    Picture {
        width: across,
        height: down,
        rgb,
        was_transparent: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::unnecessary_wraps, reason = "as the lists of them have it")]
    fn take(first: usize, second: usize, t: f64) -> Option<Take> {
        Some(Take { first, second, t })
    }

    fn only(cell: usize) -> Option<Take> {
        take(cell, cell, 0.0)
    }

    #[test]
    fn rows_run_between_centres_in_either_order() {
        let wanted = [20.0, 45.0, 40.0, -45.0, 0.0];
        let want = [
            take(0, 1, 25.0 / 90.0),
            only(0),
            take(0, 1, 5.0 / 90.0),
            only(1),
            take(0, 1, 0.5),
        ];
        assert_eq!(rows(&[45.0, -45.0], wanted.into_iter()), want);
        let want = [
            take(1, 0, 25.0 / 90.0),
            only(1),
            take(1, 0, 5.0 / 90.0),
            only(0),
            take(1, 0, 0.5),
        ];
        assert_eq!(rows(&[-45.0, 45.0], wanted.into_iter()), want);
    }

    #[test]
    fn a_row_within_a_row_of_its_pole_stands_for_all_the_way_to_it() {
        // Ten degrees from each pole, and rows ten apart at both ends.
        let lat = [80.0, 70.0, -70.0, -80.0];
        let got = rows(&lat, [90.0, -90.0].into_iter());
        assert_eq!(got, [only(0), only(3)]);
    }

    #[test]
    fn short_of_a_pole_a_row_reaches_half_way_to_where_the_next_would_be() {
        // Steps of 10 at the north end and 4 at the south.
        let lat = [50.0, 40.0, -20.0, -24.0];
        let got = rows(&lat, [55.0, 55.01, -26.0, -26.01, 90.0, -90.0].into_iter());
        assert_eq!(got, [only(0), None, only(3), None, None, None]);
        // Each end by its own step and its own gap: 4 and 10 at one, 20 and 14
        // at the other.
        let got = rows(&[80.0, 76.0, -56.0, -76.0], [90.0, 82.0, -90.0].into_iter());
        assert_eq!(got, [None, only(0), only(3)]);
        let got = rows(
            &[76.0, 56.0, -76.0, -80.0],
            [90.0, -82.0, -90.0].into_iter(),
        );
        assert_eq!(got, [only(0), only(3), None]);
    }

    #[test]
    fn columns_wrap_round_a_global_grid() {
        // From 0: longitude -180..180 takes cells 2, 3, 0, 1 in turn.
        let lon = [0.0, 90.0, 180.0, 270.0];
        let got = columns(&lon, [-180.0, -135.0, -45.0, 45.0, 157.5].into_iter());
        let want = [
            take(2, 3, 0.0),
            take(2, 3, 0.5),
            take(3, 0, 0.5),
            take(0, 1, 0.5),
            take(1, 2, 0.75),
        ];
        assert_eq!(got, want);
        // Where the first is east of -180, what is west of it is between the
        // last and the first.
        let got = columns(
            &[-135.0, -45.0, 45.0, 135.0],
            [-180.0, -157.5, 179.0].into_iter(),
        );
        assert_eq!(
            got,
            [take(3, 0, 0.5), take(3, 0, 0.75), take(3, 0, 44.0 / 90.0)]
        );
    }

    #[test]
    fn a_column_given_twice_is_taken_once() {
        let lon = [0.0, 90.0, 180.0, 270.0, 360.0];
        let got = columns(&lon, [-45.0, 0.0, 45.0].into_iter());
        assert_eq!(got, [take(3, 0, 0.5), take(0, 1, 0.0), take(0, 1, 0.5)]);
        // Westward too.
        let lon = [360.0, 270.0, 180.0, 90.0, 0.0];
        let got = columns(&lon, [-45.0, 45.0].into_iter());
        assert_eq!(got, [take(1, 0, 0.5), take(0, 3, 0.5)]);
    }

    #[test]
    fn a_regional_grid_reaches_half_a_cell_beyond_its_ends() {
        // Steps of 10 at the west end and 4 at the east, over the antimeridian.
        let lon = [170.0, -180.0, -176.0];
        let wanted = [165.0, 164.9, 175.0, -178.0, -174.0, -173.9, 0.0];
        let want = [
            only(0),
            None,
            take(0, 1, 0.5),
            take(1, 2, 0.5),
            only(2),
            None,
            None,
        ];
        assert_eq!(columns(&lon, wanted.into_iter()), want);
        // The same, listed from the east.
        let got = columns(&[-176.0, 180.0, 170.0], [165.0, -174.0].into_iter());
        assert_eq!(got, [only(2), only(0)]);
    }

    fn grid(lat: Vec<f64>, lon: Vec<f64>, values: Vec<f64>) -> Grid {
        use super::super::axes::{Axis, FoundBy};
        let axis = |values| Axis {
            variable: String::new(),
            dimension: String::new(),
            found_by: FoundBy::Cf,
            values,
        };
        Grid {
            name: String::new(),
            units: None,
            long_name: None,
            flags: Vec::new(),
            missing: values.iter().map(|v: &f64| v.is_nan()).collect(),
            lat: axis(lat),
            lon: axis(lon),
            values,
        }
    }

    #[test]
    fn a_quantity_is_interpolated_and_a_category_is_not() {
        let grid = grid(
            vec![45.0, -45.0],
            vec![0.0, 90.0],
            vec![0.0, 4.0, 8.0, 100.0],
        );
        let (down, across) = (take(0, 1, 0.25).unwrap(), take(0, 1, 0.75).unwrap());
        let want = 0.75 * (0.25 * 0.0 + 0.75 * 4.0) + 0.25 * (0.25 * 8.0 + 0.75 * 100.0);
        assert!((value(&grid, down, across, false) - want).abs() < 1e-12);
        // Nearer the first row and the second column.
        assert_eq!(
            value(&grid, down, across, true).to_bits(),
            4.0_f64.to_bits()
        );
    }

    #[test]
    fn a_hole_takes_nothing_from_the_cells_beside_it() {
        let grid = grid(
            vec![45.0, -45.0],
            vec![0.0, 90.0],
            vec![2.0, f64::NAN, 6.0, 6.0],
        );
        let down = take(0, 1, 0.25).unwrap();
        // In the cell beside the hole: the other three, by their weights.
        let got = value(&grid, down, take(0, 1, 0.5).unwrap(), false);
        let want = (2.0 * 0.375 + 6.0 * 0.125 + 6.0 * 0.125) / 0.625;
        assert!((got - want).abs() < 1e-12, "{got}");
        // In the hole's own cell there is nothing.
        assert!(value(&grid, down, take(0, 1, 0.6).unwrap(), false).is_nan());
    }

    #[test]
    fn a_picture_is_fine_enough_for_the_map_and_the_grid() {
        let coarse = ([45.0, -45.0], [0.0, 120.0, 240.0]);
        assert_eq!(picture_columns(1000, &coarse.0, &coarse.1), 2000);
        // A map narrower than the grid keeps the grid's detail: half a degree.
        let lon = [0.0, 0.5, 100.0];
        assert_eq!(picture_columns(10, &coarse.0, &lon), 720);
        // The same from latitudes, and made even.
        let lat = [10.0, 9.0, -50.0];
        assert_eq!(picture_columns(10, &lat, &coarse.1), 360);
        assert_eq!(picture_columns(181, &coarse.0, &coarse.1), 362);
        assert_eq!(picture_columns(1, &coarse.0, &[0.0, 24.0]), 16);
        // Never more than the limit.
        assert_eq!(picture_columns(60_000, &coarse.0, &coarse.1), MAX_COLUMNS);
        assert_eq!(picture_columns(10, &coarse.0, &[0.0, 1e-9]), MAX_COLUMNS);
    }
}
