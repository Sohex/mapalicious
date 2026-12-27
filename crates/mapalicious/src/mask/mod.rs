//! Which parts of a world are land: the one thing the solver needs to know.

mod detect;
mod edit;
mod rules;

use std::f64::consts::PI;
use std::fmt;

pub use detect::{CONFIDENT, ColourGroup, DetectOptions, Detection, Doubt, Ice, detect_land};
pub use edit::{NotAMask, grey_levels};
pub use rules::NotBlackAndWhite;

const WORD: usize = u64::BITS as usize;

/// Why a mask could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskError {
    /// A side is zero, or the data do not hold `width * height` values.
    Size {
        width: usize,
        height: usize,
        values: usize,
    },
}

impl fmt::Display for MaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self::Size {
            width,
            height,
            values,
        } = self;
        write!(f, "{values} values do not make a {width} x {height} mask")
    }
}

impl std::error::Error for MaskError {}

/// Land and sea over the whole globe, equirectangular: north at the top and the
/// columns running from longitude -180 to 180, as in [`Image`](crate::Image).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandMask {
    width: usize,
    height: usize,
    /// A bit for each pixel, set for land. Each row starts a new word, and the
    /// bits past its end are clear.
    words: Vec<u64>,
}

/// The number of pixels of a mask of this size, if `values` is that many.
fn check_size(width: usize, height: usize, values: usize) -> Result<(), MaskError> {
    if width == 0 || height == 0 || width.checked_mul(height) != Some(values) {
        return Err(MaskError::Size {
            width,
            height,
            values,
        });
    }
    Ok(())
}

impl LandMask {
    /// A mask from a value for each pixel, row by row, `true` for land.
    ///
    /// # Errors
    ///
    /// [`MaskError::Size`] if either side is zero or `land` does not hold
    /// `width * height` values.
    pub fn from_bools(width: usize, height: usize, land: &[bool]) -> Result<Self, MaskError> {
        check_size(width, height, land.len())?;
        Ok(Self::build(width, height, |row, col| {
            land[row * width + col]
        }))
    }

    /// `land` is asked about every pixel once. The sides must not be zero.
    fn build(width: usize, height: usize, mut land: impl FnMut(usize, usize) -> bool) -> Self {
        let stride = width.div_ceil(WORD);
        let mut words = vec![0; stride * height];
        for (row, words) in words.chunks_exact_mut(stride).enumerate() {
            for col in 0..width {
                words[col / WORD] |= u64::from(land(row, col)) << (col % WORD);
            }
        }
        Self {
            width,
            height,
            words,
        }
    }

    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    fn row(&self, row: usize) -> &[u64] {
        let stride = self.width.div_ceil(WORD);
        &self.words[row * stride..][..stride]
    }

    /// Whether the pixel at `(row, col)` is land.
    ///
    /// # Panics
    ///
    /// If the pixel is outside the mask.
    #[must_use]
    pub fn get(&self, row: usize, col: usize) -> bool {
        assert!(row < self.height && col < self.width, "outside the mask");
        self.row(row)[col / WORD] >> (col % WORD) & 1 == 1
    }

    /// Whether there is land at a longitude and latitude, in degrees: that of
    /// the pixel with the nearest centre. Longitude wraps, latitude is held to
    /// the end rows, and a place half way between two pixels takes the one with
    /// the even number, as `numpy.round` does in the Python.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "pixel numbers, wrapped or clamped to be in range"
    )]
    pub fn at(&self, lon: f64, lat: f64) -> bool {
        let (row, col) = self.pixel(lon, lat);
        self.get(row, col)
    }

    /// The pixel that [`at`](Self::at) reads, as `(row, col)`.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "pixel numbers, wrapped or clamped to be in range"
    )]
    pub fn pixel(&self, lon: f64, lat: f64) -> (usize, usize) {
        let nearest =
            |along: f64, side: usize| (along * side as f64 - 0.5).round_ties_even() as i64;
        let col = nearest((lon + 180.0) / 360.0, self.width).rem_euclid(self.width as i64);
        let row = nearest((90.0 - lat) / 180.0, self.height).clamp(0, self.height as i64 - 1);
        (row as usize, col as usize)
    }

    /// How much of the globe's area is land, from 0 to 1: each row weighs as
    /// the cosine of its latitude.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
    pub fn land_fraction(&self) -> f64 {
        let (mut land, mut all) = (0.0, 0.0);
        for row in 0..self.height {
            // The cosine of the latitude, as the sine of the angle from the pole.
            let weight = ((row as f64 + 0.5) / self.height as f64 * PI).sin();
            let count: u32 = self.row(row).iter().map(|w| w.count_ones()).sum();
            land += weight * f64::from(count);
            all += weight * self.width as f64;
        }
        land / all
    }

    /// Turns a mask whose middle is at longitude `degrees` into one with 0 in
    /// the middle. The turn is to the nearest whole column, which is what most
    /// of each pixel comes from.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a column number"
    )]
    pub fn recentred(&self, degrees: f64) -> Self {
        let turns = (degrees / 360.0).rem_euclid(1.0);
        let shift = (turns * self.width as f64).round() as usize % self.width;
        Self::build(self.width, self.height, |row, col| {
            self.get(row, (col + self.width - shift) % self.width)
        })
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "small pixel numbers"
)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// A mask of any shape whose width reaches into a third word.
    fn masks() -> impl Strategy<Value = (usize, usize, Vec<bool>)> {
        (1..150_usize, 1..9_usize).prop_flat_map(|(w, h)| {
            proptest::collection::vec(any::<bool>(), w * h).prop_map(move |land| (w, h, land))
        })
    }

    #[test]
    fn the_sizes_must_match() {
        assert!(LandMask::from_bools(2, 3, &[true; 6]).is_ok());
        for (width, height, values) in [(0, 3, 0), (3, 0, 0), (2, 3, 5), (usize::MAX, 2, 6)] {
            let got = LandMask::from_bools(width, height, &[true; 6][..values]).unwrap_err();
            let want = MaskError::Size {
                width,
                height,
                values,
            };
            assert_eq!(got, want);
            assert!(got.to_string().contains("do not make"), "{got}");
        }
    }

    #[test]
    #[should_panic(expected = "outside the mask")]
    fn a_column_past_the_end_is_not_read_from_the_padding() {
        let _ = LandMask::from_bools(2, 1, &[true; 2]).unwrap().get(0, 2);
    }

    #[test]
    #[should_panic(expected = "outside the mask")]
    fn a_row_past_the_end_is_refused() {
        let _ = LandMask::from_bools(2, 1, &[true; 2]).unwrap().get(1, 0);
    }

    #[test]
    fn the_fraction_is_of_area_not_of_pixels() {
        // Three rows, centred on 60, 0 and -60: weights 0.5, 1 and 0.5.
        let middle = [false, false, true, true, false, false];
        let mask = LandMask::from_bools(2, 3, &middle).unwrap();
        assert!((mask.land_fraction() - 0.5).abs() < 1e-15);
        let top = [true, false, false, false, false, false];
        let mask = LandMask::from_bools(2, 3, &top).unwrap();
        assert!((mask.land_fraction() - 0.125).abs() < 1e-15);
    }

    proptest! {
        #[test]
        fn every_pixel_is_what_was_given((w, h, land) in masks()) {
            let mask = LandMask::from_bools(w, h, &land).unwrap();
            prop_assert_eq!((mask.width(), mask.height()), (w, h));
            for (i, &want) in land.iter().enumerate() {
                prop_assert_eq!(mask.get(i / w, i % w), want);
            }
        }

        /// A pixel's centre, moved by less than half a pixel, any number of
        /// turns round the globe, gives the pixel; past a pole, the end row.
        #[test]
        fn lookup_wraps_columns_and_clamps_rows(
            (w, h, land) in masks(),
            col in any::<prop::sample::Index>(),
            turns in -3..4_i32,
            (dx, dy) in (-0.49..0.49_f64, -0.49..0.49_f64),
            row in -20..30_i64,
        ) {
            let mask = LandMask::from_bools(w, h, &land).unwrap();
            let col = col.index(w);
            let lon = (col as f64 + 0.5 + dx) / w as f64 * 360.0 - 180.0 + f64::from(turns) * 360.0;
            let lat = 90.0 - (row as f64 + 0.5 + dy) / h as f64 * 180.0;
            let held = usize::try_from(row.max(0)).unwrap().min(h - 1);
            prop_assert_eq!(mask.at(lon, lat), mask.get(held, col));
        }

        #[test]
        fn recentring_moves_each_pixel_to_its_longitude(
            (w, h, land) in masks(),
            columns in -300..300_i32,
            part in -0.49..0.49_f64,
        ) {
            let mask = LandMask::from_bools(w, h, &land).unwrap();
            let degrees = (f64::from(columns) + part) / w as f64 * 360.0;
            let got = mask.recentred(degrees);
            for row in 0..h {
                for col in 0..w {
                    // What was `columns` to the west is now here.
                    let from = (col as i64 - i64::from(columns)).rem_euclid(w as i64) as usize;
                    prop_assert_eq!(got.get(row, col), mask.get(row, from));
                }
            }
        }

        #[test]
        fn any_place_at_all_gives_an_answer(lon in any::<f64>(), lat in any::<f64>()) {
            let _ = LandMask::from_bools(3, 2, &[true; 6]).unwrap().at(lon, lat);
        }
    }
}
