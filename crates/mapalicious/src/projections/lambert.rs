//! Lambert's equal-area azimuthal projection, as two hemispheres side by side.
//!
//! A disc of radius `sqrt 2` holds a hemisphere. A point of it at `p` from the
//! middle, `r = |p|`, shows the place at the angle `c` from the middle of the
//! hemisphere with `r = 2 sin(c / 2)`, so that the parts of its vector are
//! `p sqrt(1 - r^2 / 4)` across and `1 - r^2 / 2` outward, with no angle to
//! work out and nothing special at the middle.

use std::f64::consts::{SQRT_2, TAU};

use super::{CORNERS, SLACK};
use crate::{Cuts, Extent, Projection};

/// The discs' radius.
pub(crate) const RADIUS: f64 = SQRT_2;
/// Between the discs.
const GAP: f64 = 0.12 * RADIUS;
/// The middle of the right-hand disc; the left-hand one is as far the other way.
pub(crate) const MIDDLE: f64 = RADIUS + GAP / 2.0;

/// Where a disc's right, up and middle point on the globe.
type Frame = [[f64; 3]; 3];

/// Two hemispheres, each in a disc.
#[derive(Clone, Copy, Debug)]
pub struct Lambert {
    /// The left disc's and the right's.
    pub(crate) frames: [Frame; 2],
}

impl Lambert {
    /// Two hemispheres met at the equator's level, north up: the discs are
    /// centred on longitude 0 on the left and 180 on the right.
    #[must_use]
    pub const fn equatorial() -> Self {
        Self {
            frames: [
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
            ],
        }
    }

    /// The north pole on the left, with longitude 0 downwards, and the south
    /// on the right, with longitude 180 upwards, so that the equator reads on
    /// from one rim to the other where the two come closest.
    #[must_use]
    pub const fn polar() -> Self {
        Self {
            frames: [
                [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
                [[-1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]],
            ],
        }
    }
}

impl Projection for Lambert {
    fn extent(&self) -> Extent {
        // Half a gap is left beyond each disc.
        let x = 2.0 * RADIUS + GAP;
        Extent {
            x_min: -x,
            x_max: x,
            y_min: -RADIUS,
            y_max: RADIUS,
        }
    }

    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let right_hand = x.is_sign_positive();
        let across = if right_hand { x - MIDDLE } else { x + MIDDLE };
        let r = across.hypot(y);
        let on = r <= RADIUS + SLACK;
        if !on {
            return None;
        }
        let k = (1.0 - r * r / 4.0).sqrt();
        let [right, up, out] = self.frames[usize::from(right_hand)];
        let parts = [across * k, y * k, 1.0 - r * r / 2.0];
        Some(std::array::from_fn(|i| {
            parts[0] * right[i] + parts[1] * up[i] + parts[2] * out[i]
        }))
    }
}

impl Cuts for Lambert {
    /// One rim: the other shows the same great circle.
    fn cuts(&self) -> Vec<Vec<(f64, f64)>> {
        let corner = |i: u32| {
            let (sin, cos) = (f64::from(i) / f64::from(CORNERS) * TAU).sin_cos();
            (RADIUS * cos - MIDDLE, RADIUS * sin)
        };
        vec![(0..=CORNERS).map(corner).collect()]
    }
}
