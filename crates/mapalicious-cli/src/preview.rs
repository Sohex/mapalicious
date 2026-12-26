//! A picture with its mask marked over it, for checking the mask by eye.

use image::imageops::{self, FilterType};
use image::{ImageBuffer, Rgb};
use mapalicious::LandMask;

use crate::picture::Picture;

const NARROWEST: usize = 1024;
/// Wider than a screen shows is no help.
const WIDEST: usize = 2048;
/// A grid is drawn for a map this wide, which gives a picture of [`WIDEST`].
#[cfg(feature = "netcdf")]
pub(crate) const MAP_WIDTH: usize = 1024;

/// The colours laid over land, sea and the coast between them.
const LAND: [u8; 3] = [255, 120, 0];
const SEA: [u8; 3] = [0, 30, 110];
const COAST: [u8; 3] = [255, 0, 255];

/// The picture at another size: averaged where it is shrunk.
fn resized(picture: &Picture, width: usize, height: usize) -> Vec<u8> {
    // The sides of a picture are limited well below `u32`.
    let side = |n: usize| u32::try_from(n).expect("a picture's side");
    let from = ImageBuffer::<Rgb<u8>, &[u8]>::from_raw(
        side(picture.width),
        side(picture.height),
        picture.rgb.as_slice(),
    )
    .expect("a picture holds its pixels");
    imageops::resize(&from, side(width), side(height), FilterType::Triangle).into_raw()
}

#[allow(clippy::cast_possible_truncation, reason = "a mean of two bytes")]
fn half(a: [u8; 3], b: [u8; 3]) -> [u8; 3] {
    [0, 1, 2].map(|k| u16::midpoint(a[k].into(), b[k].into()) as u8)
}

/// The picture, its land tinted orange and its sea dark blue, with the coast
/// drawn between.
#[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
pub(crate) fn preview(picture: &Picture, mask: &LandMask) -> Picture {
    let width = picture
        .width
        .max(mask.width())
        .clamp(NARROWEST, WIDEST)
        .next_multiple_of(2);
    let height = width / 2;
    // At the centres of the preview's pixels.
    let land: Vec<bool> = (0..height)
        .flat_map(|row| (0..width).map(move |col| (col, row)))
        .map(|(col, row)| {
            let lon = (col as f64 + 0.5) / width as f64 * 360.0 - 180.0;
            let lat = 90.0 - (row as f64 + 0.5) / height as f64 * 180.0;
            mask.at(lon, lat)
        })
        .collect();
    let under = resized(picture, width, height);
    let mut rgb = Vec::with_capacity(3 * width * height);
    for row in 0..height {
        for col in 0..width {
            let here = land[row * width + col];
            // The pixel to the east, round the world, and the one to the south.
            let east = land[row * width + (col + 1) % width];
            let south = land[(row + 1).min(height - 1) * width + col];
            let colour = if here != east || here != south {
                COAST
            } else {
                let tint = if here { LAND } else { SEA };
                let at = 3 * (row * width + col);
                half([under[at], under[at + 1], under[at + 2]], tint)
            };
            rgb.extend(colour);
        }
    }
    Picture {
        width,
        height,
        rgb,
        was_transparent: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture as big as its preview, red then green, and a mask with land in the second and
    /// third quarter of the way round, on the upper half.
    fn small() -> Picture {
        let row: Vec<u8> = (0..1024)
            .flat_map(|col| if col < 512 { [200, 0, 0] } else { [0, 100, 0] })
            .collect();
        let picture = Picture {
            width: 1024,
            height: 512,
            rgb: row.repeat(512),
            was_transparent: false,
        };
        let land = [false, true, true, false, false, false, false, false];
        let mask = LandMask::from_bools(4, 2, &land).unwrap();
        preview(&picture, &mask)
    }

    fn pixel(picture: &Picture, col: usize, row: usize) -> [u8; 3] {
        let at = 3 * (row * picture.width + col);
        picture.rgb[at..at + 3].try_into().unwrap()
    }

    #[test]
    fn land_and_sea_are_tinted_and_the_coast_drawn() {
        let got = small();
        assert_eq!((got.width, got.height), (1024, 512));
        assert_eq!(got.rgb.len(), 3 * 1024 * 512);
        // Sea over red, land over red, land over green and sea over green.
        assert_eq!(pixel(&got, 100, 100), [100, 15, 55]);
        assert_eq!(pixel(&got, 300, 100), [227, 60, 0]);
        assert_eq!(pixel(&got, 700, 100), [127, 110, 0]);
        assert_eq!(pixel(&got, 900, 100), [0, 65, 55]);
        // The coast is on the western or northern pixel of the two that differ.
        for (col, row) in [(255, 100), (767, 100), (400, 255)] {
            assert_eq!(pixel(&got, col, row), COAST, "{col} {row}");
        }
        for (col, row) in [(256, 100), (768, 100), (400, 256), (400, 511)] {
            assert_ne!(pixel(&got, col, row), COAST, "{col} {row}");
        }
    }

    #[test]
    fn the_coast_is_found_across_the_antimeridian() {
        let picture = Picture {
            width: 2,
            height: 1,
            rgb: vec![0; 6],
            was_transparent: false,
        };
        let mask = LandMask::from_bools(2, 1, &[true, false]).unwrap();
        let got = preview(&picture, &mask);
        assert_eq!(pixel(&got, 1023, 7), COAST);
        assert_eq!(pixel(&got, 511, 7), COAST);
        assert_ne!(pixel(&got, 0, 7), COAST);
    }

    #[test]
    fn a_big_source_gives_the_widest_preview_and_is_averaged() {
        let width = 4096;
        // Columns of 0 and 100 by turns.
        let rgb = (0..width * 2048)
            .flat_map(|i| [if i % 2 == 0 { 0 } else { 100 }; 3])
            .collect();
        let picture = Picture {
            width,
            height: 2048,
            rgb,
            was_transparent: false,
        };
        let mask = LandMask::from_bools(2, 1, &[false; 2]).unwrap();
        let got = preview(&picture, &mask);
        assert_eq!(got.width, WIDEST);
        assert_eq!(pixel(&got, 5, 5), half([50; 3], SEA));
        // The wider of the two decides, and an odd width is made even.
        let mask = LandMask::from_bools(1501, 1, &[false; 1501]).unwrap();
        let picture = Picture {
            width: 2,
            height: 1,
            rgb: vec![0; 6],
            was_transparent: false,
        };
        let got = preview(&picture, &mask);
        assert_eq!((got.width, got.height), (1502, 751));
    }
}
