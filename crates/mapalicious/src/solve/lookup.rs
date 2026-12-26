//! Land straight from a vector, without working out its longitude and latitude.
//!
//! An angle is only wanted to find which pixel it falls in, so anything that
//! grows with it serves as well. `s / (|s| + |c|)` grows with the angle whose
//! sine and cosine are in proportion to `s` and `c`, and costs one division.
//! The pixels' edges are put through it once, and a vector's value is then
//! found among them: in a table of equal steps that names the pixel at the start
//! of each, and from there onwards. Which pixel comes out is what
//! [`LandMask::at`] would say, except for vectors within rounding of an edge.

use std::f64::consts::PI;

use crate::LandMask;

/// The stand-in for the angle of `(cos, sin)` proportional to `(c, s)`: from -2
/// to 2 as the angle goes from -180 to 180 degrees, and -1 to 1 within a
/// quarter turn of 0.
fn pseudo(s: f64, c: f64) -> f64 {
    let p = s / (s.abs() + c.abs());
    if c >= 0.0 {
        p
    } else {
        (2.0f64).copysign(s) - p
    }
}

/// One of the equal steps of a table over the stand-in: the band where the
/// step starts, and where that band ends. There is at most one edge to a step.
#[derive(Clone, Copy, Debug)]
struct Step {
    end: f64,
    band: u32,
}

/// The equal bands of one angle, found from its [`pseudo`] value.
#[derive(Clone, Debug)]
struct Bands {
    steps: Vec<Step>,
    /// The stand-in at the low end of the first band.
    from: f64,
    /// Table steps to a unit of the stand-in.
    per: f64,
}

impl Bands {
    /// `count` equal bands of the angle from `-half` to `half` radians.
    fn new(count: usize, half: f64) -> Self {
        // Where band `band` ends. The last runs on, past rounding.
        #[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
        let end = |band: usize| {
            if band + 1 == count {
                return f64::INFINITY;
            }
            let angle = (2.0 * (band + 1) as f64 / count as f64 - 1.0) * half;
            pseudo(angle.sin(), angle.cos())
        };
        let top = pseudo(half.sin(), half.cos());
        // The stand-in grows at least half as fast as the angle, so with twice
        // as many steps as bands there is at most one edge to a step.
        let steps = 2 * count;
        #[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
        let per = steps as f64 / (2.0 * top);
        let mut band = 0;
        let steps = (0..steps)
            .map(|step| {
                #[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
                let at = step as f64 / per - top;
                while at >= end(band) {
                    band += 1;
                }
                Step {
                    end: end(band),
                    band: u32::try_from(band).expect("a mask's side"),
                }
            })
            .collect();
        Self {
            steps,
            from: -top,
            per,
        }
    }

    /// The band, counted from the low end, of a stand-in value.
    #[inline]
    fn find(&self, value: f64) -> usize {
        // A conversion that saturates, so anything below is step 0.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "rounding down is what is wanted"
        )]
        let at = ((value - self.from) * self.per) as usize;
        let step = self.steps[at.min(self.steps.len() - 1)];
        step.band as usize + usize::from(value >= step.end)
    }
}

/// A mask's pixels, found from vectors.
#[derive(Clone, Debug)]
pub(super) struct Lookup {
    columns: Bands,
    /// From the south, the opposite of the mask's rows.
    rows: Bands,
    /// A bit for each pixel, set for land, row by row from the south.
    land: Vec<u64>,
    width: usize,
}

impl Lookup {
    pub(super) fn new(mask: &LandMask) -> Self {
        let (width, height) = (mask.width(), mask.height());
        let mut land = vec![0; (width * height).div_ceil(64)];
        for row in 0..height {
            for column in 0..width {
                let at = (height - 1 - row) * width + column;
                land[at / 64] |= u64::from(mask.get(row, column)) << (at % 64);
            }
        }
        Self {
            columns: Bands::new(width, PI),
            rows: Bands::new(height, PI / 2.0),
            land,
            width,
        }
    }

    /// Whether there is land where a vector points.
    #[inline]
    pub(super) fn is_land(&self, [x, y, z]: [f64; 3]) -> bool {
        let column = self.columns.find(pseudo(x, z));
        let row = self.rows.find(pseudo(y, (x * x + z * z).sqrt()));
        let at = row * self.width + column;
        self.land[at / 64] >> (at % 64) & 1 == 1
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, reason = "pixel numbers")]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::vector_from_lonlat;

    /// The pixel a vector is looked up in, `(row, column)`, rows from the
    /// north.
    fn pixel(lookup: &Lookup, height: usize, [x, y, z]: [f64; 3]) -> (usize, usize) {
        let column = lookup.columns.find(pseudo(x, z));
        let row = lookup.rows.find(pseudo(y, (x * x + z * z).sqrt()));
        (height - 1 - row, column)
    }

    /// A mask of one size, of which only the size matters here.
    fn sized(width: usize, height: usize) -> Lookup {
        Lookup::new(&LandMask::from_bools(width, height, &vec![false; width * height]).unwrap())
    }

    /// The pixel by the formula: the whole part of the way along.
    fn by_angle(width: usize, height: usize, lon: f64, lat: f64) -> (usize, usize) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "pixel numbers"
        )]
        let along = |part: f64, side: usize| ((part * side as f64).floor() as usize).min(side - 1);
        (
            along((90.0 - lat) / 180.0, height),
            along((lon + 180.0) / 360.0, width),
        )
    }

    #[test]
    fn the_stand_in_grows_with_the_angle() {
        let at = |degrees: f64| {
            let a = degrees.to_radians();
            pseudo(a.sin(), a.cos())
        };
        for (angle, want) in [(-135.0, -1.5), (-90.0, -1.0), (0.0, 0.0), (45.0, 0.5)] {
            assert!((at(angle) - want).abs() < 1e-15, "{angle}");
        }
        for (angle, want) in [(90.0, 1.0), (135.0, 1.5), (179.999_999, 2.0)] {
            assert!((at(angle) - want).abs() < 1e-7, "{angle}");
        }
        assert!((pseudo(0.0, -1.0) - 2.0).abs() < 1e-15);
        assert!((pseudo(-0.0, -1.0) + 2.0).abs() < 1e-15);
    }

    #[test]
    fn every_pixel_is_found_from_its_middle_and_near_its_corners() {
        for (width, height) in [(1, 1), (2, 1), (3, 2), (7, 5), (64, 32), (1440, 3)] {
            let lookup = sized(width, height);
            for row in 0..height {
                for column in 0..width {
                    for (dx, dy) in [(0.5, 0.5), (1e-6, 1e-6), (1.0 - 1e-6, 1.0 - 1e-6)] {
                        let lon = (column as f64 + dx) / width as f64 * 360.0 - 180.0;
                        let lat = 90.0 - (row as f64 + dy) / height as f64 * 180.0;
                        let got = pixel(&lookup, height, vector_from_lonlat(lon, lat));
                        assert_eq!(got, (row, column), "{width} x {height} at {lon} {lat}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_poles_and_the_antimeridian_are_on_the_map() {
        let lookup = sized(8, 4);
        let at = |v| pixel(&lookup, 4, v);
        assert_eq!(at([0.0, 1.0, 0.0]).0, 0);
        assert_eq!(at([0.0, -1.0, 0.0]).0, 3);
        assert_eq!(at([0.0, 0.0, -1.0]), (1, 7));
        assert_eq!(at([-0.0, 0.0, -1.0]), (1, 0));
    }

    /// Land is read from the pixel found: one pixel at a time is land.
    #[test]
    fn the_bit_read_is_the_masks_own() {
        let (width, height) = (13, 11);
        for marked in 0..width * height {
            let land: Vec<bool> = (0..width * height).map(|i| i == marked).collect();
            let lookup = Lookup::new(&LandMask::from_bools(width, height, &land).unwrap());
            for (i, &want) in land.iter().enumerate() {
                let lon = ((i % width) as f64 + 0.5) / width as f64 * 360.0 - 180.0;
                let lat = 90.0 - ((i / width) as f64 + 0.5) / height as f64 * 180.0;
                assert_eq!(
                    lookup.is_land(vector_from_lonlat(lon, lat)),
                    want,
                    "{marked} {i}"
                );
            }
        }
    }

    proptest! {
        #[test]
        fn any_vector_is_where_its_angles_say(
            width in 1..3000_usize,
            height in 1..1500_usize,
            lon in -180.0..180.0_f64,
            lat in -90.0..90.0_f64,
        ) {
            // Not within rounding of an edge, where either side will do.
            let off = |t: f64| (t - t.round()).abs() > 1e-6;
            prop_assume!(off((lon + 180.0) / 360.0 * width as f64));
            prop_assume!(off((90.0 - lat) / 180.0 * height as f64));
            let lookup = sized(width, height);
            let got = pixel(&lookup, height, vector_from_lonlat(lon, lat));
            prop_assert_eq!(got, by_angle(width, height, lon, lat));
        }
    }
}
