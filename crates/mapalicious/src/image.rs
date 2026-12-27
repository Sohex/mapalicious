//! Images as plain arrays: the library knows no file formats.

use crate::RenderError;

/// What shows where a picture can be seen through: a level of red, green or blue
/// of a pixel that is `alpha` solid, on white paper.
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "a weighted mean of bytes")]
pub fn on_white(level: u8, alpha: u8) -> u8 {
    let (c, a) = (u32::from(level), u32::from(alpha));
    ((c * a + 255 * (255 - a) + 127) / 255) as u8
}

/// A borrowed equirectangular picture of the globe: 8-bit RGB, three bytes to a
/// pixel, row-major. North is at the top and the columns run from longitude
/// -180 to 180, so the pixel at `(row, col)` is centred on longitude
/// `(col + 0.5) / width * 360 - 180` and latitude
/// `90 - (row + 0.5) / height * 180`, in degrees.
#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    width: usize,
    height: usize,
    data: &'a [u8],
}

impl<'a> Image<'a> {
    /// Wraps `data`, which holds `width * height` pixels.
    ///
    /// # Errors
    ///
    /// [`RenderError::ImageSize`] if either side is zero or `data` is not
    /// `3 * width * height` bytes long.
    pub fn new(width: usize, height: usize, data: &'a [u8]) -> Result<Self, RenderError> {
        let bytes = width.checked_mul(height).and_then(|n| n.checked_mul(3));
        if width == 0 || height == 0 || bytes != Some(data.len()) {
            return Err(RenderError::ImageSize {
                width,
                height,
                bytes: data.len(),
            });
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// As [`new`](Self::new), for data already known to fit.
    pub(crate) fn from_parts(width: usize, height: usize, data: &'a [u8]) -> Self {
        debug_assert_eq!(data.len(), width * height * 3);
        Self {
            width,
            height,
            data,
        }
    }

    /// Width and height in pixels.
    pub(crate) fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// The pixels of one row.
    pub(crate) fn row(&self, row: usize) -> &'a [[u8; 3]] {
        let start = row * self.width * 3;
        self.data[start..start + self.width * 3].as_chunks().0
    }

    /// Bilinear interpolation at a longitude and a latitude in -90..=90, in
    /// degrees. Longitude wraps; beyond the first and last rows' centres the row
    /// is held.
    ///
    /// The result is rounded to `f32`, as the Python's sampled array is.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "pixel coordinates, clamped or wrapped to be in range"
    )]
    pub(crate) fn sample(&self, lon: f64, lat: f64) -> [f64; 3] {
        let (width, height) = (self.width as f64, self.height as f64);
        let col = ((lon + 180.0) / 360.0 * width - 0.5).rem_euclid(width);
        // At most half a row past the last centre, where `bottom` holds the row.
        let row = ((90.0 - lat) / 180.0 * height - 0.5).max(0.0);
        let (tx, ty) = (col - col.floor(), row - row.floor());
        // `rem_euclid` can round up to `width` itself, so both columns wrap.
        let left = col as usize % self.width;
        let right = (left + 1) % self.width;
        let top = row as usize;
        let bottom = (top + 1).min(self.height - 1);

        let corners = [
            (top, left, (1.0 - ty) * (1.0 - tx)),
            (top, right, (1.0 - ty) * tx),
            (bottom, left, ty * (1.0 - tx)),
            (bottom, right, ty * tx),
        ];
        let mut sum = [0.0; 3];
        for (r, c, weight) in corners {
            let start = (r * self.width + c) * 3;
            for (total, &value) in sum.iter_mut().zip(&self.data[start..start + 3]) {
                *total += f64::from(value) * weight;
            }
        }
        sum.map(|v| f64::from(v as f32))
    }

    /// All the pixels, three bytes to each.
    pub(crate) fn data(&self) -> &'a [u8] {
        self.data
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_seen_through_shows_white() {
        use super::on_white;
        assert_eq!((on_white(0, 0), on_white(10, 255)), (255, 10));
        // 100 * 0.2 + 255 * 0.8, and a half rounding up.
        assert_eq!(on_white(100, 51), 224);
        assert_eq!(on_white(0, 128), 127);
        assert_eq!(on_white(1, 127), 128);
    }

    use super::*;

    /// A 4 x 2 image whose red is `10 * (4 * row + col)`, green that plus 1 and
    /// blue that plus 2. Columns are centred on -135, -45, 45 and 135, rows on
    /// 45 and -45.
    fn small() -> Vec<u8> {
        (0..8_u8)
            .flat_map(|i| [10 * i, 10 * i + 1, 10 * i + 2])
            .collect()
    }

    #[track_caller]
    fn assert_red(lon: f64, lat: f64, red: f64) {
        let data = small();
        let got = Image::new(4, 2, &data).unwrap().sample(lon, lat);
        for (g, w) in got.iter().zip([red, red + 1.0, red + 2.0]) {
            assert!((g - w).abs() < 1e-5, "({lon}, {lat}): {got:?}, not {red}");
        }
    }

    #[test]
    fn pixel_centres_give_the_pixel() {
        for (row, lat) in [(0.0, 45.0), (1.0, -45.0)] {
            for (col, lon) in [(0.0, -135.0), (1.0, -45.0), (2.0, 45.0), (3.0, 135.0)] {
                assert_red(lon, lat, 40.0 * row + 10.0 * col);
            }
        }
    }

    #[test]
    fn between_centres_is_linear() {
        // A quarter of the way from column 0 to 1, and three quarters from row
        // 0 to 1: 40 * 0.75 + 10 * 0.25.
        assert_red(-112.5, -22.5, 32.5);
        assert_red(0.0, 0.0, 35.0);
    }

    #[test]
    fn the_antimeridian_blends_the_end_columns() {
        for lon in [180.0, -180.0, 540.0] {
            assert_red(lon, 45.0, 15.0);
        }
        // A quarter of a column west of it, and east of it.
        assert_red(157.5, 45.0, 22.5);
        assert_red(-157.5, 45.0, 7.5);
    }

    #[test]
    fn the_poles_hold_the_end_rows() {
        assert_red(-135.0, 90.0, 0.0);
        assert_red(-135.0, 67.5, 0.0);
        assert_red(-135.0, -90.0, 40.0);
        assert_red(45.0, -67.5, 60.0);
    }

    #[test]
    fn a_coordinate_that_wraps_up_to_the_width_is_column_zero() {
        // -135 is column 0; a hair west of it wraps to 4.0 exactly.
        assert_red(-135.0 - 1e-14, 45.0, 0.0);
    }

    #[test]
    fn one_pixel_is_constant() {
        let image = Image::new(1, 1, &[7, 8, 9]).unwrap();
        for (lon, lat) in [(0.0, 0.0), (179.0, 89.0), (-90.0, -90.0)] {
            for (got, want) in image.sample(lon, lat).iter().zip([7.0, 8.0, 9.0]) {
                assert!((got - want).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn the_result_is_rounded_to_single_precision() {
        let data = small();
        let got = Image::new(4, 2, &data).unwrap().sample(-105.0, 45.0)[0];
        // A third of the way from 0 to 10, in f32.
        assert_eq!(got.to_bits(), f64::from(10.0_f32 / 3.0).to_bits());
    }

    #[test]
    fn sizes_must_match_the_data() {
        let data = [0; 24];
        assert!(Image::new(4, 2, &data).is_ok());
        assert!(Image::new(2, 4, &data).is_ok());
        for (width, height, bytes) in [
            (0, 2, 0),
            (4, 0, 0),
            (4, 2, 23),
            (4, 2, 21),
            (3, 2, 24),
            (usize::MAX, 2, 24),
            (usize::MAX / 2, 1, 24),
        ] {
            assert_eq!(
                Image::new(width, height, &data[..bytes]).unwrap_err(),
                RenderError::ImageSize {
                    width,
                    height,
                    bytes
                }
            );
        }
    }
}
