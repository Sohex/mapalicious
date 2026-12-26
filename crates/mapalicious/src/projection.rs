//! What every projection provides.

/// The bounding box of a map in plane coordinates, y pointing up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
}

/// A map projection, given as its inverse: from the plane to the globe.
///
/// A projection is fixed. To turn the world under the map, apply an
/// [`Orientation`](crate::Orientation) to what [`inverse`](Self::inverse)
/// returns.
pub trait Projection: Sync {
    /// The box holding the whole map.
    fn extent(&self) -> Extent;

    /// The unit vector shown at a plane point, in the rest position, with y
    /// north. `None` if the point is off the map or not finite. The map's
    /// border counts as on it.
    fn inverse(&self, x: f64, y: f64) -> Option<[f64; 3]>;
}
