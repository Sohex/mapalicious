//! A rotation of the globe.

/// A rotation, held as a unit quaternion `(w, x, y, z)`, that acts on vectors
/// actively. It is applied last: to what a projection's inverse returns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orientation {
    w: f64,
    x: f64,
    y: f64,
    z: f64,
}

impl Orientation {
    /// No rotation.
    pub const IDENTITY: Self = Self {
        w: 1.0,
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// The turn about the polar axis that carries longitude 0 to `degrees`
    /// east, which makes that the central meridian of a map.
    #[must_use]
    pub fn about_poles(degrees: f64) -> Self {
        let (sin, cos) = (degrees.to_radians() / 2.0).sin_cos();
        Self {
            w: cos,
            x: 0.0,
            y: sin,
            z: 0.0,
        }
    }

    /// The rotation given by a quaternion `(w, x, y, z)` of any length.
    /// `None` if it is zero or has a component that is not finite.
    #[must_use]
    #[allow(clippy::many_single_char_names, reason = "a quaternion's usual names")]
    pub fn new(w: f64, x: f64, y: f64, z: f64) -> Option<Self> {
        let q = [w, x, y, z];
        if !q.iter().all(|c| c.is_finite()) {
            return None;
        }
        // Dividing by the largest component first keeps the squares from
        // overflowing or vanishing.
        let largest = q.iter().fold(0.0, |m: f64, c| m.max(c.abs()));
        if largest == 0.0 {
            return None;
        }
        Some(Self::normalised(q.map(|c| c / largest)))
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "the usual names in the formula"
    )]
    fn normalised(q: [f64; 4]) -> Self {
        let length = q.iter().map(|c| c * c).sum::<f64>().sqrt();
        let [w, x, y, z] = q.map(|c| c / length);
        Self { w, x, y, z }
    }

    /// The unit quaternion, `[w, x, y, z]`.
    #[must_use]
    pub fn quaternion(self) -> [f64; 4] {
        [self.w, self.x, self.y, self.z]
    }

    /// The rotation that undoes this one.
    #[must_use]
    pub fn inverse(self) -> Self {
        Self {
            w: self.w,
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "the usual names in the formula"
    )]
    /// The rotation that applies `self` first and `next` second, both about
    /// fixed axes: the quaternion product `next * self`.
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        let [a, b, c, d] = next.quaternion();
        let [e, f, g, h] = self.quaternion();
        // Renormalised so that a long chain does not drift from unit length.
        Self::normalised([
            a * e - b * f - c * g - d * h,
            a * f + b * e + c * h - d * g,
            a * g - b * h + c * e + d * f,
            a * h + b * g - c * f + d * e,
        ])
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "the usual names in the formula"
    )]
    /// The rotation matrix, by rows, for column vectors.
    #[must_use]
    pub fn matrix(self) -> [[f64; 3]; 3] {
        let Self { w, x, y, z } = self;
        [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - w * z),
                2.0 * (x * z + w * y),
            ],
            [
                2.0 * (x * y + w * z),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - w * x),
            ],
            [
                2.0 * (x * z - w * y),
                2.0 * (y * z + w * x),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ]
    }

    /// A vector turned by this rotation. To turn many, take the
    /// [`matrix`](Self::matrix) once.
    #[must_use]
    pub fn rotate(self, v: [f64; 3]) -> [f64; 3] {
        self.matrix()
            .map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    }
}
