//! Drawing a map: one inverse projection per sample, a small tile at a time.

pub(crate) mod lines;
pub(crate) mod sampling;

use std::error::Error;
use std::fmt;
use std::ops::Range;

#[cfg(feature = "rayon")]
use rayon::prelude::*;

use crate::{Extent, Image, Orientation, Projection, lonlat_from_vector};

/// What shows where there is no map. A caller whose source has holes can paint
/// them with it.
pub const BACKGROUND: [u8; 3] = [13, 16, 21];

/// The longest side of an output, in pixels.
const MAX_SIDE: usize = 1 << 16;
/// The most pixels in an output, which is 768 MiB of RGB, or 1 GiB with the
/// outside left transparent.
const MAX_PIXELS: u64 = 1 << 28;
/// The most samples along each side of a pixel.
const MAX_SUPERSAMPLE: usize = 8;

/// The side of the tile drawn at a time, in samples, or a little over. A thread
/// holds the samples of one tile, so this bounds its memory whatever the size of
/// the map, against computing twice the samples where tiles meet. The picture
/// does not depend on it.
const TILE_SAMPLES: usize = 128;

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
    /// Leave what is off the map transparent, and give the picture an alpha
    /// channel, instead of painting it [`BACKGROUND`].
    pub transparent: bool,
}

impl Default for RenderOptions {
    /// 4000 wide, sampling to suit the source, lines every 30 degrees, outlined.
    fn default() -> Self {
        Self {
            width: 4000,
            supersample: None,
            graticule: Some(30.0),
            outline: true,
            transparent: false,
        }
    }
}

/// A drawn map: 8-bit, row-major, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    pub width: usize,
    pub height: usize,
    /// Bytes to a pixel: 3, red, green and blue, or with
    /// [`RenderOptions::transparent`] 4, those and then alpha, not
    /// premultiplied.
    pub channels: usize,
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
    let plan = plan(source.size(), projection, options)?;
    let averaged = plan.filter.map(|filter| filter.average(source));
    let source = averaged.as_ref().map_or(*source, sampling::Averaged::image);
    Ok(draw(&source, projection, orientation, options, &plan, None))
}

/// As [`render`], for a source that is finished with: the map is the same, but
/// where a filtered copy the size of the source would be made, `data` is
/// filtered in place, which saves that much memory. `data` then holds no
/// particular picture.
///
/// # Errors
///
/// As [`render`], or [`RenderError::ImageSize`] as [`Image::new`] has it. `data`
/// is left alone if there is an error.
pub fn render_overwriting(
    (width, height): (usize, usize),
    data: &mut [u8],
    projection: &dyn Projection,
    orientation: Orientation,
    options: &RenderOptions,
) -> Result<Map, RenderError> {
    Image::new(width, height, data)?;
    let mut plan = plan((width, height), projection, options)?;
    if let Some(filter) = plan.filter.take_if(|f| f.size == (width, height)) {
        filter.along_rows(data);
    }
    let source = Image::from_parts(width, height, data);
    let averaged = plan.filter.map(|filter| filter.average(&source));
    let source = averaged.as_ref().map_or(source, sampling::Averaged::image);
    Ok(draw(&source, projection, orientation, options, &plan, None))
}

/// What is settled before drawing: the map's height and how to sample.
struct Plan {
    height: usize,
    supersample: usize,
    /// How the source has to be averaged first, if it does.
    filter: Option<sampling::Filter>,
}

fn plan(
    source: (usize, usize),
    projection: &dyn Projection,
    options: &RenderOptions,
) -> Result<Plan, RenderError> {
    let height = output_height(projection.extent(), options)?;
    let (supersample, filter) = match options.supersample {
        Some(n) => (n, None),
        None => sampling::choose(source, projection, options.width, height),
    };
    Ok(Plan {
        height,
        supersample,
        filter,
    })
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

/// Draws a map as planned, in square tiles of `tile` output pixels a side.
fn draw(
    source: &Image<'_>,
    projection: &dyn Projection,
    orientation: Orientation,
    options: &RenderOptions,
    plan: &Plan,
    tile: Option<usize>,
) -> Map {
    let (width, height, supersample) = (options.width, plan.height, plan.supersample);
    let scene = Scene {
        source: *source,
        projection,
        matrix: orientation.matrix(),
        options,
        extent: projection.extent(),
        supersample,
        columns: width * supersample,
        rows: height * supersample,
        fills: fills(projection),
    };
    let tile = tile.unwrap_or_else(|| tile_side(supersample));
    let channels = if options.transparent { 4 } else { 3 };
    let mut data = vec![0; width * height * channels];
    let tiles = tiles(&mut data, width, channels, tile);
    #[cfg(feature = "rayon")]
    let tiles = tiles.into_par_iter();
    #[cfg(not(feature = "rayon"))]
    let tiles = tiles.into_iter();
    tiles.for_each(|mut tile| scene.draw(&mut tile));
    Map {
        width,
        height,
        channels,
        data,
    }
}

/// The side of a tile in output pixels.
fn tile_side(supersample: usize) -> usize {
    TILE_SAMPLES.div_ceil(supersample)
}

/// A rectangle of the output to be drawn.
struct Tile<'a> {
    /// The output column and row of its first pixel.
    left: usize,
    top: usize,
    /// Its part of each of its rows.
    rows: Vec<&'a mut [u8]>,
}

/// Cuts a picture `width` pixels wide, `channels` bytes to each, into tiles of
/// `side` pixels a side, less at the right and bottom edges.
fn tiles(data: &mut [u8], width: usize, channels: usize, side: usize) -> Vec<Tile<'_>> {
    let mut tiles = Vec::new();
    for (band, pixels) in data.chunks_mut(width * channels * side).enumerate() {
        let first = tiles.len();
        tiles.extend((0..width).step_by(side).map(|left| Tile {
            left,
            top: band * side,
            rows: Vec::new(),
        }));
        for row in pixels.chunks_mut(width * channels) {
            for (tile, part) in tiles[first..]
                .iter_mut()
                .zip(row.chunks_mut(side * channels))
            {
                tile.rows.push(part);
            }
        }
    }
    tiles
}

/// Whether a map reaches the four corners of its extent.
fn fills(projection: &dyn Projection) -> bool {
    let e = projection.extent();
    [e.x_min, e.x_max].into_iter().all(|x| {
        [e.y_min, e.y_max]
            .into_iter()
            .all(|y| projection.inverse(x, y).is_some())
    })
}

/// What every tile is drawn from. Sample rows and columns are those of the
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
    /// Whether the map fills its extent, so that the picture's border is no
    /// edge of the map.
    fills: bool,
}

/// The samples of a tile and those around it, row-major.
struct Samples {
    /// The sample row and column the arrays start at.
    top: usize,
    left: usize,
    /// Samples to a row of the arrays.
    width: usize,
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
    /// is also the furthest a sample looks, so tiles overlap by as much.
    fn margin(&self) -> usize {
        lines::CLEARANCE * self.supersample
    }

    /// `range` of the `count` sample rows or columns, and the margin about it.
    fn widened(&self, range: Range<usize>, count: usize) -> Range<usize> {
        range.start.saturating_sub(self.margin())..(range.end + self.margin()).min(count)
    }

    /// The longitude and latitude of every sample in `rows` and `columns`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "sample indices are small, and vectors narrowed on purpose"
    )]
    fn samples(&self, rows: Range<usize>, columns: Range<usize>) -> Samples {
        let count = rows.len() * columns.len();
        let mut samples = Samples {
            top: rows.start,
            left: columns.start,
            width: columns.len(),
            vector: vec![[0.0; 3]; count],
            lon: vec![0.0; count],
            lat: vec![0.0; count],
            clear: vec![0; count],
        };
        let e = self.extent;
        let mut at = 0;
        for row in rows {
            let y = e.y_max - (row as f64 + 0.5) / self.rows as f64 * (e.y_max - e.y_min);
            for col in columns.clone() {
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
        lines::distance_to_zero(&mut samples.clear, samples.width);
        if !self.fills {
            self.end_at_border(&mut samples);
        }
        samples
    }

    /// Makes what lies beyond the picture count as off the map, so that a map
    /// which only touches its box is outlined there too, and no graticule line
    /// runs out of it.
    fn end_at_border(&self, samples: &mut Samples) {
        let (top, left, width) = (samples.top, samples.left, samples.width);
        for (at, clear) in samples.clear.iter_mut().enumerate() {
            let (row, col) = (top + at / width, left + at % width);
            let beyond = (row + 1)
                .min(self.rows - row)
                .min(col + 1)
                .min(self.columns - col);
            *clear = (*clear).min(u8::try_from(beyond).unwrap_or(u8::MAX));
        }
    }

    /// The colour of one sample, or `None` off the map.
    #[allow(clippy::cast_precision_loss, reason = "at most MAX_SUPERSAMPLE")]
    fn colour(&self, samples: &Samples, row: usize, col: usize) -> Option<[f64; 3]> {
        let (row, col, width) = (row - samples.top, col - samples.left, samples.width);
        let at = row * width + col;
        let clear = usize::from(samples.clear[at]);
        if clear == 0 {
            return None;
        }
        let mut colour = self.source.sample(samples.lon[at], samples.lat[at]);
        if let Some(spacing) = self.options.graticule
            && clear > self.margin()
            && !lines::beside_cut(&samples.vector, width, row, col)
        {
            let field = |values: &[f64], wrap| lines::Field {
                degrees: values[at],
                gradient: lines::gradient(values, width, row, col, wrap),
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
        Some(colour)
    }

    /// Fills a tile.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a clamped, rounded mean"
    )]
    fn draw(&self, tile: &mut Tile<'_>) {
        let n = self.supersample;
        let (top, left) = (tile.top * n, tile.left * n);
        let bottom = top + tile.rows.len() * n;
        let channels = if self.options.transparent { 4 } else { 3 };
        let right = left + tile.rows[0].len() / channels * n;
        let samples = self.samples(
            self.widened(top..bottom, self.rows),
            self.widened(left..right, self.columns),
        );
        let pixels = tile.rows.iter_mut().enumerate().flat_map(|(j, part)| {
            let pixels = part.chunks_exact_mut(channels).enumerate();
            pixels.map(move |(i, pixel)| (top + j * n, left + i * n, pixel))
        });
        // What a sample off the map adds to its pixel: nothing where it is
        // to be seen through, which then weighs on the alpha alone.
        let outside = (!self.options.transparent).then(|| BACKGROUND.map(f64::from));
        for (row, col, pixel) in pixels {
            let (mut sum, mut covered) = ([0.0; 3], 0_u32);
            for r in row..row + n {
                for c in col..col + n {
                    let Some(colour) = self.colour(&samples, r, c).or(outside) else {
                        continue;
                    };
                    covered += 1;
                    for (total, value) in sum.iter_mut().zip(colour) {
                        *total += value;
                    }
                }
            }
            // To the nearest level, halves to even.
            let level = |value: f64| value.round_ties_even().clamp(0.0, 255.0) as u8;
            for (byte, total) in pixel.iter_mut().zip(sum) {
                *byte = level(total / f64::from(covered.max(1)));
            }
            if let Some(alpha) = pixel.get_mut(3) {
                *alpha = level(f64::from(covered) * 255.0 / (n * n) as f64);
            }
        }
    }
}

/// [`render`] with the side of the tiles given.
#[cfg(test)]
fn render_in_tiles(
    source: &Image<'_>,
    projection: &dyn Projection,
    orientation: Orientation,
    options: &RenderOptions,
    side: usize,
) -> Result<Map, RenderError> {
    let plan = plan(source.size(), projection, options)?;
    assert!(plan.filter.is_none(), "for sources drawn as they are");
    Ok(draw(
        source,
        projection,
        orientation,
        options,
        &plan,
        Some(side),
    ))
}

#[cfg(test)]
mod tests;
