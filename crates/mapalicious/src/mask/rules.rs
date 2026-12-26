//! Masks read off pictures by fixed rules, pixel by pixel.

use std::fmt;

use super::{LandMask, MaskError, check_size};
use crate::Image;

/// The alpha below which a pixel is clear, and above which it is solid.
const CLEAR: u8 = 8;
const SOLID: u8 = 247;
/// The least share of each, and the most of anything between, for
/// transparency to mean something.
const LEAST_CLEAR: f64 = 0.05;
const LEAST_SOLID: f64 = 0.01;
const MOST_BETWEEN: f64 = 0.02;

/// The most of a mask picture's pixels that may be neither near black nor near
/// white: room for smoothed coastlines, and no more.
const MOST_GREY: f64 = 0.05;

/// Why a grey picture cannot be taken for a mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotBlackAndWhite {
    Size(MaskError),
    /// Too many pixels are some way between black and white.
    Greys,
    /// Nothing is near white, yet not everything is black: the numbers of
    /// classes, such as 0 and 1, would look like this.
    Dim,
    /// Nothing is near black, yet not everything is white.
    Pale,
}

impl fmt::Display for NotBlackAndWhite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size(e) => e.fmt(f),
            Self::Greys => f.write_str("it has too many shades of grey"),
            Self::Dim => f.write_str("it is all very dark, but not all black"),
            Self::Pale => f.write_str("it is all very light, but not all white"),
        }
    }
}

impl std::error::Error for NotBlackAndWhite {}

impl LandMask {
    /// The mask drawn by a black-and-white picture: white, which is `white`, is
    /// land and black, which is 0, is sea. A few pixels may lie between, as
    /// along smoothed coasts, and count as the nearer of the two.
    ///
    /// # Errors
    ///
    /// [`NotBlackAndWhite`] if the picture is not one.
    #[allow(clippy::cast_precision_loss, reason = "a share of the pixels")]
    pub fn from_black_and_white(
        width: usize,
        height: usize,
        grey: &[u16],
        white: u16,
    ) -> Result<Self, NotBlackAndWhite> {
        check_size(width, height, grey.len()).map_err(NotBlackAndWhite::Size)?;
        let white = u32::from(white);
        let near_black = |v: u16| u32::from(v) * 8 <= white;
        let near_white = |v: u16| u32::from(v) * 8 >= white * 7;
        let between = grey
            .iter()
            .filter(|&&v| !near_black(v) && !near_white(v))
            .count();
        if between as f64 > MOST_GREY * grey.len() as f64 {
            return Err(NotBlackAndWhite::Greys);
        }
        if !grey.iter().any(|&v| near_white(v)) && grey.iter().any(|&v| v > 0) {
            return Err(NotBlackAndWhite::Dim);
        }
        if !grey.iter().any(|&v| near_black(v)) && grey.iter().any(|&v| u32::from(v) < white) {
            return Err(NotBlackAndWhite::Pale);
        }
        Ok(Self::build(width, height, |row, col| {
            u32::from(grey[row * width + col]) * 2 > white
        }))
    }

    /// The mask that a picture's transparency draws, if it draws one: solid is
    /// land and clear is sea. That is taken to be meant only if a fair part of
    /// the globe is clear, some is solid and hardly any is between; otherwise
    /// `None`, as for a picture that is solid all over.
    ///
    /// # Errors
    ///
    /// [`MaskError::Size`] if `alpha` does not hold `width * height` values.
    pub fn from_alpha(
        width: usize,
        height: usize,
        alpha: &[u8],
    ) -> Result<Option<Self>, MaskError> {
        check_size(width, height, alpha.len())?;
        let part = |keep: fn(u8) -> bool| {
            Self::build(width, height, |row, col| keep(alpha[row * width + col]))
        };
        let solid = part(|a| a > SOLID);
        let meant = part(|a| a < CLEAR).land_fraction() >= LEAST_CLEAR
            && solid.land_fraction() >= LEAST_SOLID
            && part(|a| (CLEAR..=SOLID).contains(&a)).land_fraction() <= MOST_BETWEEN;
        Ok(meant.then_some(solid))
    }

    /// The mask of a picture whose sea is one colour: a pixel is sea if each of
    /// red, green and blue is within `tolerance` of `sea`'s.
    #[must_use]
    pub fn from_sea_colour(image: &Image, sea: [u8; 3], tolerance: u8) -> Self {
        let (width, height) = image.size();
        Self::build(width, height, |row, col| {
            let pixel = image.row(row)[col];
            pixel
                .iter()
                .zip(sea)
                .any(|(&p, s)| p.abs_diff(s) > tolerance)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of pixels as a mask, or why not.
    fn drawn(grey: &[u16], white: u16) -> Result<Vec<bool>, NotBlackAndWhite> {
        let mask = LandMask::from_black_and_white(grey.len(), 1, grey, white)?;
        Ok((0..grey.len()).map(|c| mask.get(0, c)).collect())
    }

    /// `n` pixels of `value` among enough black and white to make 100.
    fn among(n: usize, value: u16) -> Vec<u16> {
        let mut grey = vec![value; n];
        grey.resize(50, 0);
        grey.resize(100, 255);
        grey
    }

    #[test]
    fn white_is_land_and_black_is_sea() {
        assert_eq!(
            drawn(&[0, 255, 255, 0], 255),
            Ok(vec![false, true, true, false])
        );
        assert_eq!(drawn(&[0, 65535], 65535), Ok(vec![false, true]));
        // All of one kind is a mask too, if exactly so.
        assert_eq!(drawn(&[0, 0], 255), Ok(vec![false, false]));
        assert_eq!(drawn(&[255, 255], 255), Ok(vec![true, true]));
        let got = LandMask::from_black_and_white(3, 1, &[0; 2], 255).unwrap_err();
        assert!(matches!(got, NotBlackAndWhite::Size(_)), "{got}");
    }

    #[test]
    fn rows_are_taken_in_turn_and_half_of_an_even_white_is_sea() {
        let mut grey = vec![0; 40];
        grey[20..].fill(16);
        grey[0] = 8;
        let mask = LandMask::from_black_and_white(20, 2, &grey, 16).unwrap();
        assert!(!mask.get(0, 0) && !mask.get(0, 19));
        assert!(mask.get(1, 0) && mask.get(1, 19));

        let mut alpha = vec![0; 40];
        alpha[20..].fill(255);
        let mask = LandMask::from_alpha(20, 2, &alpha).unwrap().unwrap();
        assert!(!mask.get(0, 19) && mask.get(1, 0));
    }

    #[test]
    fn each_refusal_says_why() {
        let size = MaskError::Size {
            width: 1,
            height: 2,
            values: 3,
        };
        for (why, want) in [
            (NotBlackAndWhite::Size(size), "1 x 2"),
            (NotBlackAndWhite::Greys, "shades of grey"),
            (NotBlackAndWhite::Dim, "very dark"),
            (NotBlackAndWhite::Pale, "very light"),
        ] {
            assert!(why.to_string().contains(want), "{why}");
        }
    }

    #[test]
    fn a_few_greys_go_to_the_nearer_end() {
        for (value, land) in [(127, false), (128, true), (100, false), (200, true)] {
            let got = drawn(&among(5, value), 255).unwrap();
            assert_eq!(got[..5], [land; 5], "{value}");
        }
        assert_eq!(drawn(&among(6, 128), 255), Err(NotBlackAndWhite::Greys));
    }

    #[test]
    fn near_black_and_near_white_are_within_an_eighth() {
        // 31 * 8 <= 255 < 32 * 8, and 224 * 8 >= 255 * 7 > 223 * 8.
        for value in [31, 224] {
            assert!(drawn(&among(40, value), 255).is_ok(), "{value}");
        }
        for value in [32, 223] {
            let got = drawn(&among(40, value), 255);
            assert_eq!(got, Err(NotBlackAndWhite::Greys), "{value}");
        }
        // Exactly an eighth and seven eighths.
        assert!(drawn(&[0, 2, 14, 16], 16).is_ok());
    }

    #[test]
    fn labels_and_washed_out_pictures_are_refused() {
        assert_eq!(drawn(&[0, 1, 1], 255), Err(NotBlackAndWhite::Dim));
        assert_eq!(drawn(&[254, 255], 255), Err(NotBlackAndWhite::Pale));
        assert_eq!(drawn(&[254, 254], 255), Err(NotBlackAndWhite::Pale));
        assert_eq!(drawn(&[0, 255], 65535), Err(NotBlackAndWhite::Dim));
    }

    /// One row, so that area is count.
    fn alpha(clear: usize, between: usize, solid: usize, at: [u8; 3]) -> Option<usize> {
        let data = [vec![at[0]; clear], vec![at[1]; between], vec![at[2]; solid]].concat();
        let mask = LandMask::from_alpha(data.len(), 1, &data).unwrap()?;
        Some((0..data.len()).filter(|&c| mask.get(0, c)).count())
    }

    #[test]
    fn transparency_means_something_when_it_is_clear_cut() {
        let plain = [0, 128, 255];
        assert_eq!(alpha(50, 0, 50, plain), Some(50));
        assert_eq!(alpha(5, 2, 93, plain), Some(93));
        assert_eq!(alpha(99, 0, 1, plain), Some(1));
        // Too little clear, too much between, too little solid.
        assert_eq!(alpha(4, 0, 96, plain), None);
        assert_eq!(alpha(50, 3, 47, plain), None);
        assert_eq!(alpha(100, 0, 0, plain), None);
        assert_eq!(alpha(0, 0, 100, plain), None);
        // Where clear and solid end.
        assert_eq!(alpha(50, 3, 47, [7, 7, 248]), Some(47));
        assert_eq!(alpha(50, 3, 47, [0, 8, 255]), None);
        assert_eq!(alpha(50, 3, 47, [0, 247, 255]), None);
        assert_eq!(alpha(50, 3, 47, [0, 248, 255]), Some(50));
        // 247 is not yet solid, and 8 no longer clear.
        assert_eq!(alpha(50, 2, 48, [0, 247, 255]), Some(48));
        assert_eq!(alpha(4, 2, 94, [0, 8, 255]), None);
        assert!(LandMask::from_alpha(2, 2, &[0; 3]).is_err());
    }

    #[test]
    fn sea_is_within_the_tolerance_in_every_channel() {
        let data = [
            [10, 100, 200],
            [13, 97, 203],
            [14, 100, 200],
            [10, 96, 200],
            [10, 100, 204],
        ];
        let image = Image::new(5, 1, data.as_flattened()).unwrap();
        let mask = LandMask::from_sea_colour(&image, [10, 100, 200], 3);
        let got: Vec<bool> = (0..5).map(|c| mask.get(0, c)).collect();
        assert_eq!(got, [false, false, true, true, true]);
    }
}
