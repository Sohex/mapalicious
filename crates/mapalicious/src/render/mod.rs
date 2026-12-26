//! Drawing a map: one inverse projection per sample, a few rows at a time.

mod lines;
mod sampling;

use std::error::Error;
use std::fmt;

#[cfg(feature = "rayon")]
use rayon::prelude::*;

use crate::{Extent, Image, Orientation, Projection, lonlat_from_vector};

/// What shows where there is no map.
const BACKGROUND: [f64; 3] = [13.0, 16.0, 21.0];

/// The longest side of an output, in pixels.
const MAX_SIDE: usize = 1 << 16;
/// The most pixels in an output, which is 768 MiB of RGB.
const MAX_PIXELS: u64 = 1 << 28;
/// The most samples along each side of a pixel.
const MAX_SUPERSAMPLE: usize = 8;

/// Sample rows drawn at a time, or a little over. It only trades memory against
/// the samples computed twice where bands meet; the picture does not depend on
/// it.
const BAND_SAMPLES: usize = 32;

/// How to draw a map.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderOptions {
    /// Width in pixels. The height follows from the projection's extent.
    pub width: usize,
    /// Samples along each side of a pixel, 1 to 8, averaged to make it. `None`
    /// chooses by how much finer than the map the source is, so that every
    /// pixel averages the source over the area it covers: 2 x 2 samples up to
    /// two source pixels to an output pixel, more beyond that, with the source
    /// averaged down first where needed. A number reads the source as it is.
    pub supersample: Option<usize>,
    /// Degrees between graticule lines, or `None` for no graticule.
    pub graticule: Option<f64>,
    /// Whether to draw the edge of the area that has a map.
    pub outline: bool,
}

impl Default for RenderOptions {
    /// 4000 wide, sampling to suit the source, lines every 30 degrees, outlined.
    fn default() -> Self {
        Self {
            width: 4000,
            supersample: None,
            graticule: Some(30.0),
            outline: true,
        }
    }
}

/// A drawn map: 8-bit RGB, three bytes to a pixel, row-major, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

/// Why something cannot be drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderError {
    /// A source image with a zero side, or data of the wrong length.
    ImageSize {
        width: usize,
        height: usize,
        bytes: usize,
    },
    /// An extent that is empty or not finite.
    Extent(Extent),
    /// Supersampling outside 1 to 8.
    Supersample(usize),
    /// A graticule spacing that is not a positive finite number of degrees.
    Graticule(f64),
    /// An output with no pixels, a side over 65536 or more than 2^28 pixels.
    OutputSize { width: usize, height: usize },
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ImageSize {
                width,
                height,
                bytes,
            } => write!(
                f,
                "a {width} x {height} RGB image cannot be made of {bytes} bytes"
            ),
            Self::Extent(e) => write!(
                f,
                "the projection's extent, x {} to {} and y {} to {}, is not a finite area",
                e.x_min, e.x_max, e.y_min, e.y_max
            ),
            Self::Supersample(n) => {
                write!(f, "supersampling must be 1 to {MAX_SUPERSAMPLE}, not {n}")
            }
            Self::Graticule(spacing) => write!(
                f,
                "graticule spacing must be a positive number of degrees, not {spacing}"
            ),
            Self::OutputSize { width, height } => write!(
                f,
                "cannot draw a {width} x {height} map: each side must be 1 to {MAX_SIDE} \
                 pixels, and there can be at most {MAX_PIXELS} pixels"
            ),
        }
    }
}

impl Error for RenderError {}

/// Draws `source` in a projection, with the world turned by `orientation`.
///
/// With the `rayon` feature the rows are drawn on the current rayon thread
/// pool. The result is the same either way.
///
/// # Errors
///
/// A [`RenderError`] if the options or the projection's extent ask for
/// something that cannot be drawn.
pub fn render(
    source: &Image<'_>,
    projection: &dyn Projection,
    orientation: Orientation,
    options: &RenderOptions,
) -> Result<Map, RenderError> {
    render_in_bands(source, projection, orientation, options, None)
}

/// The width and height of the map [`render`] would draw, found without drawing
/// it, so that a mistake can be reported before any slow work.
///
/// # Errors
///
/// The [`RenderError`] that [`render`] would return for these options.
pub fn map_size(
    projection: &dyn Projection,
    options: &RenderOptions,
) -> Result<(usize, usize), RenderError> {
    let height = output_height(projection.extent(), options)?;
    Ok((options.width, height))
}

/// The output's height, after checking everything that was asked for.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "`as` saturates, and the result is then range checked"
)]
fn output_height(extent: Extent, options: &RenderOptions) -> Result<usize, RenderError> {
    let across = extent.x_max - extent.x_min;
    let up = extent.y_max - extent.y_min;
    if !(across > 0.0 && across.is_finite() && up > 0.0 && up.is_finite()) {
        return Err(RenderError::Extent(extent));
    }
    if let Some(n) = options.supersample
        && !(1..=MAX_SUPERSAMPLE).contains(&n)
    {
        return Err(RenderError::Supersample(n));
    }
    if let Some(spacing) = options.graticule
        && !(spacing > 0.0 && spacing.is_finite())
    {
        return Err(RenderError::Graticule(spacing));
    }
    let width = options.width;
    let height = (width as f64 * up / across).round_ties_even() as usize;
    let sides = [width, height];
    if !sides.iter().all(|side| (1..=MAX_SIDE).contains(side))
        || width as u64 * height as u64 > MAX_PIXELS
    {
        return Err(RenderError::OutputSize { width, height });
    }
    Ok(height)
}

fn render_in_bands(
    source: &Image<'_>,
    projection: &dyn Projection,
    orientation: Orientation,
    options: &RenderOptions,
    band_rows: Option<usize>,
) -> Result<Map, RenderError> {
    let extent = projection.extent();
    let height = output_height(extent, options)?;
    let width = options.width;
    let (supersample, averaged) = match options.supersample {
        Some(n) => (n, None),
        None => sampling::choose(source, projection, width, height),
    };
    let scene = Scene {
        source: averaged.as_ref().map_or(*source, sampling::Averaged::image),
        projection,
        matrix: orientation.matrix(),
        options,
        extent,
        supersample,
        columns: width * supersample,
        rows: height * supersample,
    };
    let band_rows = band_rows.unwrap_or_else(|| BAND_SAMPLES.div_ceil(supersample));
    let mut data = vec![0; width * height * 3];
    let band_bytes = width * 3 * band_rows;
    #[cfg(feature = "rayon")]
    let bands = data.par_chunks_mut(band_bytes);
    #[cfg(not(feature = "rayon"))]
    let bands = data.chunks_mut(band_bytes);
    bands.enumerate().for_each(|(band, pixels)| {
        scene.draw(band * band_rows, pixels);
    });
    Ok(Map {
        width,
        height,
        data,
    })
}

/// What every band is drawn from. Sample rows and columns are those of the
/// supersampled picture.
struct Scene<'a> {
    source: Image<'a>,
    projection: &'a dyn Projection,
    matrix: [[f64; 3]; 3],
    options: &'a RenderOptions,
    extent: Extent,
    supersample: usize,
    columns: usize,
    rows: usize,
}

/// The samples of a band and the rows around it.
struct Samples {
    /// The sample row the arrays start at.
    first: usize,
    /// What each sample shows, in single precision to save memory; zero where
    /// there is no map.
    vector: Vec<[f32; 3]>,
    /// Degrees; 0 where there is no map.
    lon: Vec<f64>,
    lat: Vec<f64>,
    /// City-block distance to the nearest sample with no map; 0 is one.
    clear: Vec<u8>,
}

impl Scene<'_> {
    /// How far from the edge of the map the graticule stops, in samples. This
    /// is also the furthest a sample looks, so bands overlap by as much.
    fn margin(&self) -> usize {
        2 * self.supersample
    }

    /// The longitude and latitude of every sample in `rows`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "sample indices are small, and vectors narrowed on purpose"
    )]
    fn samples(&self, rows: std::ops::Range<usize>) -> Samples {
        let count = rows.len() * self.columns;
        let mut samples = Samples {
            first: rows.start,
            vector: vec![[0.0; 3]; count],
            lon: vec![0.0; count],
            lat: vec![0.0; count],
            clear: vec![0; count],
        };
        let e = self.extent;
        let mut at = 0;
        for row in rows {
            let y = e.y_max - (row as f64 + 0.5) / self.rows as f64 * (e.y_max - e.y_min);
            for col in 0..self.columns {
                let x = e.x_min + (col as f64 + 0.5) / self.columns as f64 * (e.x_max - e.x_min);
                if let Some(v) = self.projection.inverse(x, y) {
                    let turned = self.matrix.map(|m| m[0] * v[0] + m[1] * v[1] + m[2] * v[2]);
                    samples.vector[at] = turned.map(|c| c as f32);
                    (samples.lon[at], samples.lat[at]) = lonlat_from_vector(turned);
                    samples.clear[at] = u8::MAX;
                }
                at += 1;
            }
        }
        lines::distance_to_zero(&mut samples.clear, self.columns);
        samples
    }

    /// The colour of one sample.
    #[allow(clippy::cast_precision_loss, reason = "at most MAX_SUPERSAMPLE")]
    fn colour(&self, samples: &Samples, row: usize, col: usize) -> [f64; 3] {
        let row = row - samples.first;
        let at = row * self.columns + col;
        let clear = usize::from(samples.clear[at]);
        if clear == 0 {
            return BACKGROUND;
        }
        let mut colour = self.source.sample(samples.lon[at], samples.lat[at]);
        if let Some(spacing) = self.options.graticule
            && clear > self.margin()
            && !lines::beside_cut(&samples.vector, self.columns, row, col)
        {
            let field = |values: &[f64], wrap| lines::Field {
                degrees: values[at],
                gradient: lines::gradient(values, self.columns, row, col, wrap),
            };
            colour = lines::graticule(
                colour,
                field(&samples.lat, false),
                field(&samples.lon, true),
                spacing,
                self.supersample as f64 * lines::line_scale(self.options.width),
            );
        }
        // Half an output pixel wide, but never under a sample.
        if self.options.outline && clear <= self.supersample.div_ceil(2) {
            colour = lines::outline(colour);
        }
        colour
    }

    /// Fills `pixels`, whole output rows starting at row `top`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a clamped, rounded mean"
    )]
    fn draw(&self, top: usize, pixels: &mut [u8]) {
        let (n, width) = (self.supersample, self.options.width);
        let first = top * n;
        let end = first + pixels.len() / (width * 3) * n;
        let samples =
            self.samples(first.saturating_sub(self.margin())..(end + self.margin()).min(self.rows));
        for (i, pixel) in pixels.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let (row, col) = (first + i / width * n, i % width * n);
            let mut sum = [0.0; 3];
            for r in row..row + n {
                for c in col..col + n {
                    let colour = self.colour(&samples, r, c);
                    for (total, value) in sum.iter_mut().zip(colour) {
                        *total += value;
                    }
                }
            }
            for (byte, total) in pixel.iter_mut().zip(sum) {
                // To the nearest level, halves to even.
                *byte = (total / (n * n) as f64).round_ties_even().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests;
