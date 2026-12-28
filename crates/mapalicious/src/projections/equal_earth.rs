//! Equal Earth (Savric, Patterson and Jenny, 2018): an equal-area
//! pseudocylinder.
//!
//! With `sin t = (sqrt 3 / 2) sin lat`, the height is a polynomial in `t`,
//! solved for it by Newton's method, and the longitude then follows from the
//! width.

use std::f64::consts::{FRAC_PI_3, PI};

use super::{SLACK, side, vector};
use crate::{Cuts, Extent, Projection};

/// The polynomial's coefficients, of `t`, `t^3`, `t^7` and `t^9`.
pub(crate) const A: [f64; 4] = [1.340_264, -0.081_106, 0.000_893, 0.003_796];
/// `sqrt 3 / 2`, the sine of the `t` at a pole.
pub(crate) const M: f64 = 0.866_025_403_784_438_6;
/// Newton steps, enough for every height from the start below.
pub(crate) const STEPS: usize = 6;

/// The Equal Earth projection, with the central meridian in the middle.
#[derive(Clone, Copy, Debug, Default)]
pub struct EqualEarth;

/// The height of the parallel at `t`.
fn height(t: f64) -> f64 {
    let t2 = t * t;
    t * (A[0] + t2 * (A[1] + t2 * t2 * (A[2] + A[3] * t2)))
}

/// Its derivative.
fn slope(t: f64) -> f64 {
    let t2 = t * t;
    A[0] + t2 * (3.0 * A[1] + t2 * t2 * (7.0 * A[2] + 9.0 * A[3] * t2))
}

/// The `t` Newton's method starts from: that of the polynomial's first term.
fn start(y: f64) -> f64 {
    y / A[0]
}

/// The width of the map for each radian of longitude at `t`.
fn width(t: f64) -> f64 {
    t.cos() / (M * slope(t))
}

impl Projection for EqualEarth {
    fn extent(&self) -> Extent {
        let (x, y) = (PI * width(0.0), height(FRAC_PI_3));
        Extent {
            x_min: -x,
            x_max: x,
            y_min: -y,
            y_max: y,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        // Asked this way round so that a NaN is off the map.
        let on = y.abs() <= height(FRAC_PI_3) + SLACK;
        if !on {
            return None;
        }
        let mut t = start(y);
        for _ in 0..STEPS {
            t = (t - (height(t) - y) / slope(t)).clamp(-FRAC_PI_3, FRAC_PI_3);
        }
        let lon = x / width(t);
        let on = lon.abs() <= PI + SLACK;
        if !on {
            return None;
        }
        let sin_lat = t.sin() / M;
        // `M^2 - sin^2 t` as a product, which keeps its digits near a pole.
        let cos_lat = ((FRAC_PI_3 - t).sin() * (FRAC_PI_3 + t).sin())
            .max(0.0)
            .sqrt()
            / M;
        Some(vector(lon.sin_cos(), (sin_lat, cos_lat)))
    }
}

impl Cuts for EqualEarth {
    /// The antimeridian, along the right-hand side.
    fn cuts(&self) -> Vec<Vec<(f64, f64)>> {
        side(|lat| {
            let t = (M * lat.sin()).asin();
            (PI * width(t), height(t))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The paper's first coefficient is the height for each radian of `t` at
    /// the equator.
    #[test]
    fn the_start_is_the_first_term_solved() {
        for t in [-1.0, -0.2, 0.0, 0.5] {
            let got = start(1.340_264 * t);
            assert!((got - t).abs() < 1e-15, "{t}: {got}");
        }
    }
}
