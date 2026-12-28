//! Mending a mask by hand, and the forms a mask is passed about in.

use std::fmt;

use super::detect::grid::Grid;
use super::{Detection, LandMask, MaskError, NotBlackAndWhite};

/// Why a picture cannot be taken for a mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAMask {
    /// Some of it can be seen through.
    Transparent,
    /// Some of it is not a shade of grey.
    Colour,
    Greys(NotBlackAndWhite),
}

impl fmt::Display for NotAMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transparent => f.write_str("it is partly transparent"),
            Self::Colour => f.write_str("it has colour"),
            Self::Greys(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for NotAMask {}

/// The level of each pixel of a picture that is grey all over; `None` if any
/// has a colour.
pub fn grey_levels(colours: impl IntoIterator<Item = [u16; 3]>) -> Option<Vec<u16>> {
    colours
        .into_iter()
        .map(|[r, g, b]| (r == g && g == b).then_some(r))
        .collect()
}

impl LandMask {
    /// The mask drawn by a picture, which has to be opaque and grey: see
    /// [`from_black_and_white`](Self::from_black_and_white). `colours` are its
    /// red, green and blue in levels up to `white`, and `alpha` its alpha in 8
    /// bits, or nothing for a picture that has none.
    ///
    /// # Errors
    ///
    /// [`NotAMask`] if the picture is not one.
    pub fn from_picture(
        width: usize,
        height: usize,
        colours: impl IntoIterator<Item = [u16; 3]>,
        alpha: impl IntoIterator<Item = u8>,
        white: u16,
    ) -> Result<Self, NotAMask> {
        if alpha.into_iter().any(|a| a < u8::MAX) {
            return Err(NotAMask::Transparent);
        }
        let grey = grey_levels(colours).ok_or(NotAMask::Colour)?;
        Self::from_black_and_white(width, height, &grey, white).map_err(NotAMask::Greys)
    }

    /// [`from_picture`](Self::from_picture) of 8-bit red, green, blue and
    /// alpha.
    ///
    /// # Errors
    ///
    /// [`NotAMask`] if the picture is not one.
    pub fn from_rgba_picture(width: usize, height: usize, rgba: &[u8]) -> Result<Self, NotAMask> {
        let (pixels, rest) = rgba.as_chunks::<4>();
        if !rest.is_empty() {
            // Not a whole number of pixels, so never the right number.
            let size = super::MaskError::Size {
                width,
                height,
                values: pixels.len(),
            };
            return Err(NotAMask::Greys(NotBlackAndWhite::Size(size)));
        }
        let colours = pixels.iter().map(|p| [p[0], p[1], p[2]].map(u16::from));
        let alpha = pixels.iter().map(|p| p[3]);
        Self::from_picture(width, height, colours, alpha, u8::MAX.into())
    }

    /// A grey level for each pixel, row by row: 255 for land and 0 for sea.
    #[must_use]
    pub fn grey(&self) -> Vec<u8> {
        self.bools()
            .into_iter()
            .map(|land| if land { u8::MAX } else { 0 })
            .collect()
    }

    /// A bit for each pixel, set for land, row by row with no gap between the
    /// rows, the lowest bit of the first word first. What the browser's shader
    /// reads.
    #[must_use]
    pub fn bits(&self) -> Vec<u32> {
        let mut bits = vec![0; (self.width * self.height).div_ceil(32)];
        for (at, land) in self.bools().into_iter().enumerate() {
            bits[at / 32] |= u32::from(land) << (at % 32);
        }
        bits
    }

    /// The mask that [`bits`](Self::bits) wrote.
    ///
    /// # Errors
    ///
    /// [`MaskError::Size`] if that is not the words of a mask of this size.
    pub fn from_bits(width: usize, height: usize, bits: &[u32]) -> Result<Self, MaskError> {
        let pixels = width.checked_mul(height).unwrap_or(0);
        if pixels == 0 || bits.len() != pixels.div_ceil(32) {
            return Err(MaskError::Size {
                width,
                height,
                values: bits.len(),
            });
        }
        Ok(Self::build(width, height, |row, col| {
            let at = row * width + col;
            bits[at / 32] >> (at % 32) & 1 == 1
        }))
    }

    fn bools(&self) -> Vec<bool> {
        (0..self.height)
            .flat_map(|row| (0..self.width).map(move |col| self.get(row, col)))
            .collect()
    }

    /// Turns all land to sea and all sea to land.
    pub fn invert(&mut self) {
        *self = Self::build(self.width, self.height, |row, col| !self.get(row, col));
    }

    /// Turns the one stretch of land, or of sea, that the pixel `(row, col)` is
    /// part of into the other. Stretches join as detection joins them: side by
    /// side, round the back of the picture, and over each pole.
    ///
    /// # Panics
    ///
    /// If the pixel is outside the mask.
    pub fn flip_region(&mut self, row: usize, col: usize) {
        assert!(row < self.height && col < self.width, "outside the mask");
        let regions = Grid::new(self.width, self.height).regions(&self.bools());
        let chosen = regions.of[row * self.width + col];
        *self = Self::build(self.width, self.height, |row, col| {
            self.get(row, col) != (regions.of[row * self.width + col] == chosen)
        });
    }
}

impl Detection {
    /// Turns all land to sea and all sea to land, groups and all.
    pub fn invert(&mut self) {
        self.mask.invert();
        self.invert_ice();
        self.recount();
    }

    /// [`LandMask::flip_region`] of the mask. A colour group is then land if
    /// most of it is.
    ///
    /// # Panics
    ///
    /// If the pixel is outside the mask.
    pub fn flip_region(&mut self, row: usize, col: usize) {
        self.mask.flip_region(row, col);
        self.recount();
    }

    /// Sets each group's `land` from the mask.
    pub(super) fn recount(&mut self) {
        let grid = Grid::new(self.mask.width(), self.mask.height());
        let mut areas = vec![(0, 0); self.groups.len()];
        for (at, (&group, is_land)) in self.group_of.iter().zip(self.mask.bools()).enumerate() {
            let (land, all) = &mut areas[usize::from(group)];
            *all += grid.weight(at);
            if is_land {
                *land += grid.weight(at);
            }
        }
        for (group, (land, all)) in self.groups.iter_mut().zip(areas) {
            group.land = land * 2 > all;
        }
    }
}

#[cfg(test)]
mod tests;
