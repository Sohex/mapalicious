//! Winkel's tripel: the mean of the equirectangular projection, with standard
//! parallel `acos(2 / pi)`, and Aitoff's.
//!
//! It has no closed inverse, so Newton's method solves the forward formulae
//! with their exact derivatives. With `a` the angle of Aitoff's projection,
//! `cos a = cos(lat) cos(lon / 2)`, everything is worked out from
//! `sin a = sqrt(sin^2 lat + cos^2 lat sin^2 (lon / 2))`, which loses no
//! digits at the centre, where an arccosine would. The same steps serve 32-bit
//! floats: from the same start, four of them are then within a millionth of a
//! radian.

use std::f64::consts::{FRAC_2_PI, FRAC_PI_2, PI};

use super::{SLACK, side, vector};
use crate::{Cuts, Extent, Projection};

/// The cosine of the standard parallel.
pub(crate) const COS_STANDARD: f64 = FRAC_2_PI;
/// Half the map's width: the equator's end, `(pi + 2) / 2`.
const HALF_WIDTH: f64 = FRAC_PI_2 + 1.0;
/// The most Newton steps, one more than any point of the map needs from the
/// start below.
const STEPS: usize = 7;
/// How far past the antimeridian the steps may wander, so that a point off the
/// map is solved for and then seen to be off it.
pub(crate) const BEYOND: f64 = PI + 0.5;
/// How near, squared, a place has to come to the point for the step from it to
/// be the last: Newton's steps square the miss, to rounding.
const CLOSE: f64 = 1e-16;

/// Winkel's tripel projection, with the central meridian in the middle.
#[derive(Clone, Copy, Debug, Default)]
pub struct WinkelTripel;

/// The forward formulae at a place, and their derivatives.
struct Forward {
    at: (f64, f64),
    /// `[dx/dlon, dx/dlat]` and `[dy/dlon, dy/dlat]`.
    jacobian: [[f64; 2]; 2],
}

fn forward(lon: f64, lat: f64) -> Forward {
    let (sin_lat, cos_lat) = lat.sin_cos();
    let (sin_half, cos_half) = (lon / 2.0).sin_cos();
    let cos_a = cos_lat * cos_half;
    let across = cos_lat * sin_half;
    // Not `hypot`, which is slow and guards against overflow there is none of.
    let sin_a = (sin_lat * sin_lat + across * across).sqrt();
    let a = sin_a.atan2(cos_a);
    // `a / sin a`, and how it changes with `a`, over `sin a` once more. Only
    // the steps feel an error in the second, so its series serves widely.
    let ratio = if sin_a > 0.0 { a / sin_a } else { 1.0 };
    let change = if a > 0.05 {
        (sin_a - a * cos_a) / (sin_a * sin_a * sin_a)
    } else {
        1.0 / 3.0 + a * a * (2.0 / 15.0)
    };
    // The ratio's derivatives, through `d cos a = -sin a da`.
    let by_lat = change * sin_lat * cos_half;
    let by_lon = change * cos_lat * sin_half / 2.0;
    Forward {
        at: (
            f64::midpoint(lon * COS_STANDARD, 2.0 * cos_lat * sin_half * ratio),
            f64::midpoint(lat, sin_lat * ratio),
        ),
        jacobian: [
            [
                (COS_STANDARD + cos_lat * cos_half * ratio + 2.0 * cos_lat * sin_half * by_lon)
                    / 2.0,
                -sin_lat * sin_half * ratio + cos_lat * sin_half * by_lat,
            ],
            [
                sin_lat * by_lon / 2.0,
                (1.0 + cos_lat * ratio + sin_lat * by_lat) / 2.0,
            ],
        ],
    }
}

/// The longitude Newton's method starts from: right along the equator and on the
/// pole lines, and close between.
fn start(x: f64, lat: f64) -> f64 {
    (2.0 * x / (COS_STANDARD + lat.cos())).clamp(-BEYOND, BEYOND)
}

/// The longitude and latitude, in radians, that are drawn at a plane point.
#[allow(clippy::many_single_char_names, reason = "coordinates and a matrix")]
fn solve(x: f64, y: f64) -> Option<(f64, f64)> {
    // The pole lines are the top and bottom of the map.
    if !(y.abs() <= FRAC_PI_2 + SLACK && x.abs() <= HALF_WIDTH + SLACK) {
        return None;
    }
    let mut lat = y.clamp(-FRAC_PI_2, FRAC_PI_2);
    let mut lon = start(x, lat);
    for _ in 0..STEPS {
        let Forward { at, jacobian } = forward(lon, lat);
        let [[a, b], [c, d]] = jacobian;
        let (off_x, off_y) = (at.0 - x, at.1 - y);
        let det = a * d - b * c;
        lon = (lon - (off_x * d - off_y * b) / det).clamp(-BEYOND, BEYOND);
        lat = (lat - (off_y * a - off_x * c) / det).clamp(-FRAC_PI_2, FRAC_PI_2);
        if off_x * off_x + off_y * off_y < CLOSE {
            // A point off the map is solved for too, past the antimeridian.
            return (lon.abs() <= PI + SLACK).then_some((lon, lat));
        }
    }
    None
}

impl Projection for WinkelTripel {
    fn extent(&self) -> Extent {
        Extent {
            x_min: -HALF_WIDTH,
            x_max: HALF_WIDTH,
            y_min: -FRAC_PI_2,
            y_max: FRAC_PI_2,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let (lon, lat) = solve(x, y)?;
        Some(vector(lon.sin_cos(), lat.sin_cos()))
    }
}

impl Cuts for WinkelTripel {
    /// The antimeridian, along the right-hand side. The pole lines are no cut:
    /// each is one place of the globe.
    fn cuts(&self) -> Vec<Vec<(f64, f64)>> {
        side(|lat| forward(PI, lat).at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the equator and along a pole line the map is evenly spaced, so the
    /// longitude there follows from `x` alone.
    #[test]
    fn the_start_is_right_on_the_equator_and_the_pole_lines() {
        for lon in [-3.0, -1.2, 0.0, 0.4, 3.1] {
            for (x, lat) in [
                (f64::midpoint(lon * FRAC_2_PI, lon), 0.0),
                (lon * FRAC_2_PI / 2.0, FRAC_PI_2),
            ] {
                let got = start(x, lat);
                assert!((got - lon).abs() < 1e-15, "{lon} {lat}: {got}");
            }
        }
        assert!((start(10.0, 0.0) - (PI + 0.5)).abs() < 1e-15);
        assert!((start(-10.0, 0.0) + (PI + 0.5)).abs() < 1e-15);
    }

    /// The derivatives against central differences of the formulae.
    #[test]
    fn the_derivatives_are_exact() {
        let h = 1e-6;
        // Some of these are just inside the angles the series serves.
        for lon in [-3.1, -1.7, -0.3, 0.0, 0.02, 0.09, 1.1, 2.6, 3.12] {
            for lat in [-1.57, -1.0, -0.04, 0.0, 0.001, 0.049, 0.06, 0.8, 1.5] {
                let got = forward(lon, lat).jacobian;
                let by = |a: (f64, f64), b: (f64, f64)| {
                    [(a.0 - b.0) / (2.0 * h), (a.1 - b.1) / (2.0 * h)]
                };
                let lons = by(forward(lon + h, lat).at, forward(lon - h, lat).at);
                let lats = by(forward(lon, lat + h).at, forward(lon, lat - h).at);
                for (row, got) in got.iter().enumerate() {
                    // The series for small angles is good to its third term.
                    for (got, want) in got.iter().zip([lons[row], lats[row]]) {
                        assert!(
                            (got - want).abs() < 1e-8,
                            "{lon} {lat} row {row}: {got} {want}"
                        );
                    }
                }
            }
        }
    }
}
