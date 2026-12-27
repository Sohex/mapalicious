//! Choosing how to sample, so that a pixel of a small map averages all of the
//! source that it covers.
//!
//! Up to two source pixels to an output pixel, the usual 2 x 2 samples are no
//! more than a source pixel apart and nothing need change. Beyond that there are
//! more samples, and beyond eight along a side the source is first averaged down.
//! Averaging down also averages each row along its length towards the poles,
//! where an equirectangular picture has far more columns than the globe has
//! room for, so that samples a pixel apart there would skip most of them.

#[cfg(feature = "rayon")]
use rayon::prelude::*;

use super::MAX_SUPERSAMPLE;
use crate::{Image, Projection};

/// The samples along each side of a pixel when the source is not much finer
/// than the map.
pub(crate) const USUAL: usize = 2;
/// Points along each side of the grid that measures the map's scale.
const PROBES: usize = 64;

/// A source averaged to suit a map.
pub(super) struct Averaged {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

impl Averaged {
    pub(super) fn image(&self) -> Image<'_> {
        Image::from_parts(self.width, self.height, &self.data)
    }
}

/// How a source has to be averaged before it is sampled.
#[derive(Clone, Copy)]
pub(super) struct Filter {
    /// The size of the picture it becomes: never larger than the source.
    pub(super) size: (usize, usize),
    /// The arc of the globe between neighbouring samples, in radians.
    apart: f64,
}

impl Filter {
    /// The source averaged into a picture of its own.
    pub(super) fn average(self, source: &Image<'_>) -> Averaged {
        average(source, self.size, self.apart)
    }

    /// The same written over the source itself, for a filter that keeps the
    /// source's size.
    pub(super) fn along_rows(self, data: &mut [u8]) {
        along_rows(data, self.size, self.apart);
    }
}

/// The samples along each side of a pixel for a `width` x `height` map of a
/// source of this size, and how to average it if as it is will not do.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small whole numbers"
)]
pub(super) fn choose(
    (columns, rows): (usize, usize),
    projection: &dyn Projection,
    width: usize,
    height: usize,
) -> (usize, Option<Filter>) {
    let finest = (std::f64::consts::TAU / columns as f64).min(std::f64::consts::PI / rows as f64);
    let arc = pixel_arc(projection, width, height);
    // Source pixels across an output pixel. A map too small to probe gives 0.
    let footprint = arc / finest;
    if footprint <= USUAL as f64 {
        return (USUAL, None);
    }
    let shrink = (footprint / MAX_SUPERSAMPLE as f64).ceil();
    let supersample = (footprint / shrink).ceil() as usize;
    let shrink = shrink as usize;
    let size = (columns.div_ceil(shrink), rows.div_ceil(shrink));
    let apart = arc / supersample as f64;
    (supersample, Some(Filter { size, apart }))
}

/// The arc of the globe across one output pixel, in radians: the side of the
/// square with the area a pixel covers, taking the median over the map so that
/// cuts and the most stretched parts do not count. 0 if no probe is on the map.
#[allow(
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "small whole numbers, and the usual names for coordinates and vectors"
)]
fn pixel_arc(projection: &dyn Projection, width: usize, height: usize) -> f64 {
    let e = projection.extent();
    let (across, up) = (e.x_max - e.x_min, e.y_max - e.y_min);
    let (right, down) = (across / width as f64, up / height as f64);
    let mut areas = Vec::with_capacity(PROBES * PROBES);
    for i in 0..PROBES * PROBES {
        let x = e.x_min + ((i % PROBES) as f64 + 0.5) / PROBES as f64 * across;
        let y = e.y_max - ((i / PROBES) as f64 + 0.5) / PROBES as f64 * up;
        let corner = [(x, y), (x + right, y), (x, y - down)].map(|(x, y)| projection.inverse(x, y));
        if let [Some(at), Some(east), Some(south)] = corner {
            let a: [f64; 3] = std::array::from_fn(|k| east[k] - at[k]);
            let b: [f64; 3] = std::array::from_fn(|k| south[k] - at[k]);
            let normal = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            areas.push(normal.iter().map(|c| c * c).sum::<f64>().sqrt());
        }
    }
    areas.sort_by(f64::total_cmp);
    areas.get(areas.len() / 2).map_or(0.0, |area| area.sqrt())
}

/// The mean of a periodic row of pixels from `low` to `high`, in pixels, from
/// its running sums: `sums[i]` is the sum of the first `i`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel positions within a turn or two of the row"
)]
fn mean_over(sums: &[[f64; 3]], low: f64, high: f64) -> [f64; 3] {
    let length = sums.len() - 1;
    let up_to = |t: f64| -> [f64; 3] {
        let turns = (t / length as f64).floor();
        let within = t - turns * length as f64;
        let whole = (within as usize).min(length - 1);
        let part = within - whole as f64;
        std::array::from_fn(|k| {
            let pixel = sums[whole + 1][k] - sums[whole][k];
            turns * sums[length][k] + sums[whole][k] + part * pixel
        })
    };
    let (a, b) = (up_to(low), up_to(high));
    std::array::from_fn(|k| (b[k] - a[k]) / (high - low))
}

/// The running sums of a row of pixels, starting from nothing.
fn running(row: impl Iterator<Item = [f64; 3]>) -> Vec<[f64; 3]> {
    let mut total = [0.0; 3];
    let after = row.map(|pixel| {
        total = std::array::from_fn(|k| total[k] + pixel[k]);
        total
    });
    std::iter::once([0.0; 3]).chain(after).collect()
}

/// The pixels over which a row is averaged, in a picture of this size: `apart`
/// radians of arc along its row, and at least the one pixel.
#[allow(clippy::cast_precision_loss, reason = "pixel positions")]
fn window(row: usize, (width, height): (usize, usize), apart: f64) -> f64 {
    let lat = std::f64::consts::PI * (0.5 - (row as f64 + 0.5) / height as f64);
    (apart * width as f64 / (std::f64::consts::TAU * lat.cos())).clamp(1.0, width as f64)
}

/// Writes a row of pixels, each the mean over `window` pixels about it of the
/// row whose running sums these are.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel positions, and means of bytes"
)]
fn smooth(sums: &[[f64; 3]], window: f64, out: &mut [u8]) {
    for (col, pixel) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let middle = col as f64 + 0.5;
        let mean = mean_over(sums, middle - window / 2.0, middle + window / 2.0);
        *pixel = mean.map(|v| v.round_ties_even() as u8);
    }
}

/// Averages each row of a `size` picture along itself, in place.
fn along_rows(data: &mut [u8], size: (usize, usize), apart: f64) {
    let draw = |(row, out): (usize, &mut [u8])| {
        let window = window(row, size, apart);
        // Over one pixel the mean is the pixel.
        if window <= 1.0 {
            return;
        }
        let pixels = out.as_chunks::<3>().0;
        let sums = running(pixels.iter().map(|p| p.map(f64::from)));
        smooth(&sums, window, out);
    };
    let row_bytes = size.0 * 3;
    #[cfg(feature = "rayon")]
    data.par_chunks_mut(row_bytes).enumerate().for_each(draw);
    #[cfg(not(feature = "rayon"))]
    data.chunks_mut(row_bytes).enumerate().for_each(draw);
}

/// The source averaged over the pixels of a `size` picture, each the area
/// weighted mean of what it covers, then along each row over `apart` radians of
/// arc wherever that is more than one of the new pixels.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel positions"
)]
fn average(source: &Image<'_>, size: (usize, usize), apart: f64) -> Averaged {
    let (columns, rows) = source.size();
    let (width, height) = size;
    // A picture that keeps its size has only its rows to average.
    if size == (columns, rows) {
        let mut data = source.data().to_vec();
        along_rows(&mut data, size, apart);
        return Averaged {
            width,
            height,
            data,
        };
    }
    let (wide, tall) = (columns as f64 / width as f64, rows as f64 / height as f64);
    let mut data = vec![0; width * height * 3];
    let draw = |(row, out): (usize, &mut [u8])| {
        // The source rows under this one, weighted by how much of each.
        let (top, bottom) = (row as f64 * tall, (row + 1) as f64 * tall);
        let mut column = vec![[0.0; 3]; columns];
        for under in top as usize..(bottom.ceil() as usize).min(rows) {
            let weight = (bottom.min((under + 1) as f64) - top.max(under as f64)) / (bottom - top);
            for (total, pixel) in column.iter_mut().zip(source.row(under)) {
                for (total, &value) in total.iter_mut().zip(pixel) {
                    *total += f64::from(value) * weight;
                }
            }
        }
        let sums = running(column.into_iter());
        let shrunk = running(
            (0..width).map(|col| mean_over(&sums, col as f64 * wide, (col + 1) as f64 * wide)),
        );

        smooth(&shrunk, window(row, size, apart), out);
    };
    let row_bytes = width * 3;
    #[cfg(feature = "rayon")]
    data.par_chunks_mut(row_bytes).enumerate().for_each(draw);
    #[cfg(not(feature = "rayon"))]
    data.chunks_mut(row_bytes).enumerate().for_each(draw);
    Averaged {
        width,
        height,
        data,
    }
}

#[cfg(test)]
mod tests;
